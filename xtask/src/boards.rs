//! Compares the lists of boards with the files that ST, Zephyr, Nordic and
//! Raspberry Pi publish, and brings them up to date. For each board of ST that is
//! new or changed, a program is built.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use regex::Regex;

use crate::{
    projects::{build_blinkwright, output, target},
    sdk_boards, st_versions,
};

const SOURCE: &str = "https://github.com/STMicroelectronics/STM32_open_pin_data";
const LIST: &str = "crates/project/data/boards.txt";
const CHIPS: &str = "crates/project/data/stm32.txt";

/// They are another board with an addition.
const LEFT_OUT: [&str; 2] = ["STM32F4-DISCO-AudioPack", "P-NUCLEO-WB55-NUCLEO"];
/// Where ST's files are wrong, and its manual UM1956 is right.
const LIGHTS: [(&str, &str); 3] = [
    ("NUCLEO-F031K6", "PB3"),
    ("NUCLEO-F042K6", "PB3"),
    ("NUCLEO-F303K8", "PB3"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct Board {
    chip: String,
    light: Option<String>,
    supply: Option<String>,
}

impl Board {
    fn line(&self, name: &str) -> String {
        let supply = self.supply.as_ref().map(|supply| format!(" {supply}"));
        let light = self.light.as_deref().unwrap_or("-");
        format!("{name} {} {light}{}", self.chip, supply.unwrap_or_default())
    }
}

type Boards = BTreeMap<String, Board>;

pub fn run(root: &Path, option: Option<&str>) -> Result<String, String> {
    let writes = match option {
        None => false,
        Some("--write") => true,
        Some(_) => return Err("usage: cargo xtask boards [--write]".into()),
    };
    let sdks = sdk_boards::run(root, writes)?;
    let st = of_st(root, writes)?;
    let versions = st_versions::run(root, writes)?;
    Ok([sdks, st, versions].concat().join("\n"))
}

fn of_st(root: &Path, writes: bool) -> Result<Vec<String>, String> {
    let read = |name: &str| {
        fs::read_to_string(root.join(name)).map_err(|error| format!("{name}: {error}"))
    };
    let (own, chips) = (read(LIST)?, read(CHIPS)?);
    let chips = chips.lines().filter(|line| line.starts_with("STM32"));
    let chips: HashSet<_> = chips.filter_map(|line| line.split(' ').next()).collect();
    let folder = download(root)?;
    let (new, unknown) = boards_in(&folder.join("boards"), &chips)?;
    if new.is_empty() {
        return Err(format!(
            "{SOURCE} has no boards any more. Look at its folders"
        ));
    }
    if !unknown.is_empty() {
        println!("Left out, because their chip is not in {CHIPS}:");
        println!("  {}", unknown.join(", "));
    }
    let old = parse(&own);
    let changes = differences(&old, &new);
    for (_, line) in &changes {
        println!("{line}");
    }
    if changes.is_empty() {
        return Ok(vec![format!("{LIST} has all {} boards of ST", new.len())]);
    }
    if !writes {
        return Ok(vec![advice(LIST, changes.len())]);
    }
    let head = own.lines().filter(|line| line.starts_with('#'));
    let head = head.map(str::to_owned);
    let lines = head.chain(new.iter().map(|(name, board)| board.line(name)));
    let text: String = lines.map(|line| line + "\n").collect();
    fs::write(root.join(LIST), text).map_err(|error| format!("{LIST}: {error}"))?;
    let changed = changes.iter().map(|(name, _)| *name);
    let changed: Vec<_> = changed.filter(|name| new.contains_key(*name)).collect();
    build_each(root, &changed)?;
    Ok(vec![format!(
        "{LIST} has {} boards now. Correct the numbers in docs/commands.md and features.toml",
        new.len()
    )])
}

pub(crate) fn advice(list: &str, count: usize) -> String {
    format!("{list} has {count} differences. `cargo xtask boards --write` takes them over")
}

/// Only the folder with the boards. The others have hundreds of megabytes.
fn download(root: &Path) -> Result<PathBuf, String> {
    let folder = target(root).join("open-pin-data");
    fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let git = |arguments: &[&str]| {
        let mut git = Command::new("git");
        git.current_dir(&folder)
            .args(["-c", "core.longpaths=true", "-c", "core.autocrlf=false"])
            .args(arguments);
        output(&mut git)
    };
    if !folder.join(".git").exists() {
        git(&["init", "--quiet"])?;
        git(&["remote", "add", "origin", SOURCE])?;
        git(&["sparse-checkout", "set", "boards"])?;
    }
    let from = ["fetch", "--quiet", "--depth", "1", "--filter=blob:none"];
    git(&[&from[..], &["origin", "HEAD"]].concat())?;
    git(&["checkout", "--quiet", "--force", "--detach", "FETCH_HEAD"])?;
    Ok(folder)
}

fn parse(list: &str) -> Boards {
    let lines = list.lines().filter(|line| !line.starts_with('#'));
    let boards = lines.filter_map(|line| {
        let mut words = line.split_whitespace().map(str::to_owned);
        let name = words.next()?;
        let board = Board {
            chip: words.next()?,
            light: words.next().filter(|pin| pin != "-"),
            supply: words.next(),
        };
        Some((name, board))
    });
    boards.collect()
}

fn differences<'a>(old: &'a Boards, new: &'a Boards) -> Vec<(&'a str, String)> {
    let mut all: Vec<_> = Vec::new();
    for (name, board) in new {
        match old.get(name) {
            None => all.push((name.as_str(), format!("new      {}", board.line(name)))),
            Some(own) if own != board => {
                let text = format!("changed  {}, was {}", board.line(name), own.line(name));
                all.push((name.as_str(), text));
            }
            Some(_) => {}
        }
    }
    let gone = old.keys().filter(|name| !new.contains_key(*name));
    all.extend(gone.map(|name| (name.as_str(), format!("gone     {name}"))));
    all
}

/// All boards, and the names of those with a chip that Blinkwright does not know.
fn boards_in(folder: &Path, chips: &HashSet<&str>) -> Result<(Boards, Vec<String>), String> {
    let files = fs::read_dir(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let mut files: Vec<_> = files.flatten().map(|entry| entry.path()).collect();
    files.retain(|path| path.extension().is_some_and(|kind| kind == "ioc"));
    files.sort();
    let reader = Reader::new();
    let (mut boards, mut unknown) = (Boards::new(), Vec::new());
    for file in files {
        let bytes = fs::read(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        match reader.read(&String::from_utf8_lossy(&bytes), chips) {
            Some((name, Some(board))) => {
                // Several files describe one board, and some without its light.
                let is_poorer = board.light.is_none()
                    && boards.get(&name).is_some_and(|own| own.light.is_some());
                if !is_poorer {
                    boards.insert(name, board);
                }
            }
            Some((name, None)) => unknown.push(name),
            None => {}
        }
    }
    for (name, light) in LIGHTS {
        if let Some(board) = boards.get_mut(name) {
            board.light = Some(light.into());
        }
    }
    leave_out(&mut boards);
    unknown.sort();
    unknown.dedup();
    Ok((boards, unknown))
}

fn leave_out(boards: &mut Boards) {
    // The same board once more, such as NUCLEO-L476RG2.
    let twice = boards.iter().filter(|(name, board)| {
        let first = name.strip_suffix('2').and_then(|name| boards.get(name));
        let is_same = |first: &Board| (&first.chip, &first.light) == (&board.chip, &board.light);
        name.starts_with("NUCLEO") && first.is_some_and(is_same)
    });
    let twice: Vec<_> = twice.map(|(name, _)| name.clone()).collect();
    boards.retain(|name, _| !twice.contains(name) && !LEFT_OUT.contains(&name.as_str()));
}

/// Reads the settings of a board for STM32CubeMX.
struct Reader {
    pin: Regex,
    light: Regex,
    /// A light with one of these words shares its pin, or needs more than a pin.
    other: Regex,
    number: Regex,
}

impl Reader {
    fn new() -> Self {
        let regex = |text: &str| Regex::new(text).expect("tested below");
        Self {
            pin: regex(r"(?-u)^P([A-K])(\d+)"),
            light: regex(r"(?i-u)\bLED|^LD\d|_LED|LED\b|LED\d"),
            other: regex(
                r"(?i-u)SPI|SCK|USB|WIFI|BLE\b|LED4_BLE|MEMS|ARD|CEC|BOOT|ENUM|PWM|TIM|ERR|TP_|BL_|BACK|LCD|VDD|INT|_K\b|_A\b",
            ),
            number: regex(r"(?i-u)(?:LED|LD)_?(\d+)"),
        }
    }

    /// `None` if the file names no board, and no board if its chip is not known.
    fn read(&self, text: &str, chips: &HashSet<&str>) -> Option<(String, Option<Board>)> {
        let lines = text.lines().filter_map(|line| line.split_once('='));
        let values: HashMap<_, _> = lines.collect();
        let name = values.get("board")?.trim();
        let plain = |c: u8| c.is_ascii_alphanumeric() || c == b'-';
        if name.is_empty() || !name.bytes().all(plain) {
            return None;
        }
        let Some(chip) = values.get("Mcu.UserName").and_then(|id| chip(id, chips)) else {
            return Some((name.to_owned(), None));
        };
        let has_supply = chip.starts_with("STM32H7") && !chip.starts_with("STM32H7S");
        let supply = values.get("RCC.SupplySource").filter(|_| has_supply);
        let board = Board {
            light: self.light(&values, &chip),
            supply: supply.map(|name| (*name).to_owned()),
            chip,
        };
        Some((name.to_owned(), Some(board)))
    }

    /// The best light: a green one, then the one with the lowest number.
    fn light(&self, values: &HashMap<&str, &str>, chip: &str) -> Option<String> {
        let pin = |text: &str| Some(self.pin.find(text)?.as_str().to_owned());
        let on_chip = values.iter().filter(|(key, _)| {
            let number = key.strip_prefix("Mcu.Pin");
            number.is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
        });
        let on_chip: HashSet<_> = on_chip.filter_map(|(_, value)| pin(value)).collect();
        let lights = values.iter().filter_map(|(key, label)| {
            let owner = key.strip_suffix(".GPIO_Label")?;
            let pin = pin(owner).filter(|pin| on_chip.contains(pin))?;
            if !self.light.is_match(label) || self.other.is_match(label) {
                return None;
            }
            let signal = values.get(format!("{owner}.Signal").as_str());
            if signal.is_some_and(|signal| *signal != "GPIO_Output") {
                return None;
            }
            // These have a supply of their own, which is off after a reset.
            let is_second = pin.strip_prefix("PG").and_then(|n| n.parse::<u8>().ok());
            let has_second = ["L4", "L5", "U5", "U3"].contains(&chip.get(5..7)?);
            if has_second && is_second.is_some_and(|number| number > 1) {
                return None;
            }
            let number = self.number.captures(label);
            let number = number.and_then(|found| found[1].parse().ok());
            let is_other_color = !label.to_ascii_lowercase().contains("green");
            Some((is_other_color, number.unwrap_or(50_u32), pin, *label))
        });
        lights.min().map(|(_, _, pin, _)| pin)
    }
}

/// The name in our table, from one with the package, such as `STM32G071RBTx`.
fn chip(id: &str, chips: &HashSet<&str>) -> Option<String> {
    let part = id.get(..if id.starts_with("STM32WBA") { 12 } else { 11 })?;
    // The last letter tells of another supply or another memory.
    let ends = ["Q", "A", "X"].into_iter().filter(|end| id.ends_with(end));
    let mut names = ends.map(|end| format!("{part}-{end}"));
    let special = names.find(|name| chips.contains(name.as_str()));
    special.or_else(|| chips.contains(part).then(|| part.to_owned()))
}

fn build_each(root: &Path, names: &[&str]) -> Result<(), String> {
    if names.is_empty() {
        return Ok(());
    }
    let program = build_blinkwright(root)?;
    let folder = target(root).join("boards");
    let mut failed = Vec::new();
    for name in names {
        let project = folder.join(name);
        fs::remove_dir_all(&project).ok();
        fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        let id = format!("{}-hal", name.to_ascii_lowercase());
        let blinkwright = |folder: &Path, arguments: &[&str]| {
            output(Command::new(&program).arg("-C").arg(folder).args(arguments))
        };
        let made = blinkwright(&folder, &["install", "--board", &id])
            .and_then(|_| blinkwright(&folder, &["new", name, "--board", &id]))
            .and_then(|_| blinkwright(&project, &["build"]));
        match made {
            Ok(_) => println!("built    {name}"),
            Err(why) => {
                println!("failed   {name}: {why}");
                failed.push(*name);
            }
        }
    }
    match failed.is_empty() {
        true => Ok(()),
        false => Err(format!("no program for {}", failed.join(", "))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NUCLEO: &str = "Mcu.Pin0=PA5\nMcu.Pin1=PC7\nMcu.Pin2=PB1\nMcu.UserName=STM32H723ZGTx\n\
        PA5.GPIO_Label=LD1 [Red]\nPC7.GPIO_Label=LD2 [Green]\nPB1.GPIO_Label=USB_LED\n\
        PK3.GPIO_Label=LD0 [Green]\nPC7.Signal=GPIO_Output\n\
        RCC.SupplySource=PWR_LDO_SUPPLY\nboard=NUCLEO-H723ZG\n";

    fn read(text: &str) -> Option<(String, Option<Board>)> {
        let chips = HashSet::from(["STM32H723ZG", "STM32L552ZE", "STM32L552ZE-Q"]);
        Reader::new().read(text, &chips)
    }

    #[test]
    fn finds_the_light_of_a_board() {
        let (name, board) = read(NUCLEO).unwrap();
        let line = board.unwrap().line(&name);
        // The chip has no PK3, and the light of the USB port is not free.
        assert_eq!(line, "NUCLEO-H723ZG STM32H723ZG PC7 PWR_LDO_SUPPLY");
        let shared = NUCLEO.replace("PC7.Signal=GPIO_Output", "PC7.Signal=TIM3_CH2");
        let light = |text: &str| read(text).unwrap().1.unwrap().light;
        assert_eq!(light(&shared).as_deref(), Some("PA5"));
        assert_eq!(light(&NUCLEO.replace("GPIO_Label", "Mode")), None);
    }

    #[test]
    fn a_chip_must_be_in_the_table() {
        let chip = |id: &str| {
            let text = NUCLEO.replace("STM32H723ZGTx", id);
            read(&text).unwrap().1.map(|board| board.chip)
        };
        assert_eq!(chip("STM32L552ZETxQ").as_deref(), Some("STM32L552ZE-Q"));
        assert_eq!(chip("STM32L552ZETx").as_deref(), Some("STM32L552ZE"));
        assert_eq!(chip("STM32C5A3ZGTx"), None);
        assert_eq!(read(&NUCLEO.replace("board=", "name=")), None);
    }

    #[test]
    fn leaves_out_the_same_board_twice() {
        let mut boards = parse(
            "NUCLEO-F446RE X PA5\nNUCLEO-F446RE2 X PA5\nNUCLEO-L1 Y PA5\nNUCLEO-L12 Z PA5\nP-NUCLEO-WB55-NUCLEO W PB5\n",
        );
        leave_out(&mut boards);
        let names: Vec<_> = boards.into_keys().collect();
        assert_eq!(names, ["NUCLEO-F446RE", "NUCLEO-L1", "NUCLEO-L12"]);
    }

    #[test]
    fn tells_what_is_new_and_what_is_gone() {
        let old = parse("# head\nA X PA1\nB X -\nC X PA2 PWR_LDO_SUPPLY\n");
        let mut new = old.clone();
        assert!(differences(&old, &new).is_empty());
        new.remove("A");
        new.get_mut("B").unwrap().light = Some("PB1".into());
        new.insert("D".into(), old["C"].clone());
        let lines: Vec<_> = differences(&old, &new)
            .into_iter()
            .map(|(_, line)| line)
            .collect();
        assert_eq!(
            lines,
            [
                "changed  B X PB1, was B X -",
                "new      D X PA2 PWR_LDO_SUPPLY",
                "gone     A"
            ]
        );
    }
}
