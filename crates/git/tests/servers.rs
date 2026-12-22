//! Servers that want a password or a passphrase, on this computer.

use std::{
    fs,
    io::{BufRead as _, BufReader, Read as _, Write as _},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use git::{
    Cancel, Error, Repository,
    ask::{Asker, Kind, Question},
};

const INSIDE: &str = "BLINKWRIGHT_SERVERS_TEST";
/// `me:open` in Base64.
const LOGIN: &str = "Authorization: Basic bWU6b3Blbg==";

fn main() {
    // Git and SSH have started this program with a question.
    if let Some(code) = git::ask::answer() {
        std::process::exit(code);
    }
    // Lists of tests are asked for by some tools.
    if std::env::args().any(|argument| argument == "--list") {
        return;
    }
    if let Some(folder) = std::env::var_os(INSIDE) {
        return test(&Place(folder.into()));
    }
    let folder = std::env::temp_dir().join(format!("blinkwright-servers-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let folder = dunce::canonicalize(folder).unwrap();
    fs::write(folder.join("settings"), "[init]\ndefaultBranch=main\n").unwrap();
    // The settings of the user must not matter. SSH ignores `HOME`, so it gets
    // a file of its own.
    let ssh = format!("ssh -F '{}'", folder.join("ssh-settings").display());
    let mut command = Command::new(std::env::current_exe().unwrap());
    for name in ["GIT_ASKPASS", "SSH_ASKPASS", "SSH_AUTH_SOCK"] {
        command.env_remove(name);
    }
    let status = command
        .env(INSIDE, &folder)
        .env("GIT_CONFIG_GLOBAL", folder.join("settings"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_SSH_COMMAND", ssh)
        .status()
        .unwrap();
    fs::remove_dir_all(&folder).ok();
    std::process::exit(status.code().unwrap_or(1));
}

fn test(place: &Place) {
    place.create_server();
    asks_for_name_and_password(place);
    println!("test asks_for_name_and_password ... ok");
    asks_about_the_server_and_for_the_passphrase(place);
    println!("test asks_about_the_server_and_for_the_passphrase ... ok");
}

struct Place(PathBuf);

fn run(program: &str, folder: &Path, arguments: &[&str]) {
    let output = Command::new(program)
        .current_dir(folder)
        .args(arguments)
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{program} {arguments:?}: {errors}");
}

impl Place {
    /// A repository that can also be served as plain files.
    fn create_server(&self) {
        let work = self.0.join("work");
        fs::create_dir(&work).unwrap();
        fs::write(work.join("main.c"), "one\n").unwrap();
        let author = ["-c", "user.name=Test", "-c", "user.email=test@example.com"];
        run("git", &work, &["init", "-q"]);
        run("git", &work, &["add", "."]);
        run(
            "git",
            &work,
            &[&author[..], &["commit", "-qm", "First"]].concat(),
        );
        run(
            "git",
            &self.0,
            &["clone", "-q", "--bare", "work", "server.git"],
        );
        run("git", &self.0.join("server.git"), &["update-server-info"]);
    }

    fn clone(&self, address: &str, name: &str, asker: &Asker) -> git::Result<PathBuf> {
        let folder = self.0.join(name);
        git::clone(address, &folder, &Cancel::default(), Some(asker))?;
        assert_eq!(fs::read_to_string(folder.join("main.c")).unwrap(), "one\n");
        Ok(folder)
    }
}

type Seen = Arc<Mutex<Vec<Question>>>;

/// Answers by the kind of question, and remembers what was asked.
fn asker(answer: fn(Kind) -> Option<&'static str>) -> (Asker, Seen) {
    let seen = Seen::default();
    let questions = seen.clone();
    let program = std::env::current_exe().unwrap();
    let asker = Asker::new(&program, move |question| {
        let kind = question.kind;
        questions.lock().unwrap().push(question);
        answer(kind).map(str::to_owned)
    });
    (asker, seen)
}

fn kinds(seen: &Seen) -> Vec<Kind> {
    seen.lock().unwrap().drain(..).map(|q| q.kind).collect()
}

/// Serves files to everybody who knows the password.
fn serve_files(root: PathBuf) -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            reply(stream, &root).ok();
        }
    });
    port
}

fn reply(mut stream: TcpStream, root: &Path) -> std::io::Result<()> {
    let lines = BufReader::new(stream.try_clone()?).lines();
    let head: Vec<String> = lines
        .map_while(Result::ok)
        .take_while(|line| !line.is_empty())
        .collect();
    let path = head.first().and_then(|line| line.split(' ').nth(1));
    let path = path.unwrap_or("/").split('?').next().unwrap();
    let (status, body) = if !head.iter().any(|line| line == LOGIN) {
        (
            "401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"",
            Vec::new(),
        )
    } else if let Ok(body) = fs::read(root.join(path.trim_start_matches('/'))) {
        ("200 OK", body)
    } else {
        ("404 Not Found", Vec::new())
    };
    let length = body.len();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    )?;
    stream.write_all(&body)
}

fn asks_for_name_and_password(place: &Place) {
    let port = serve_files(place.0.clone());
    let address = format!("http://127.0.0.1:{port}/server.git");
    let (good, seen) = asker(|kind| match kind {
        Kind::Name => Some("me"),
        _ => Some("open"),
    });
    let folder = place.clone(&address, "http", &good).unwrap();
    let questions = seen.lock().unwrap().clone();
    let host = format!("http://127.0.0.1:{port}");
    assert_eq!(questions[0].address(), Some((host.clone(), None)));
    assert_eq!(questions[1].address(), Some((host, Some("me".into()))));
    assert_eq!(kinds(&seen), [Kind::Name, Kind::Secret]);
    // Nothing of it stays in the repository.
    let settings = fs::read_to_string(folder.join(".git/config")).unwrap();
    assert!(!settings.contains("open") && !settings.contains("me@"));

    let mut repository = Repository::find(&folder).unwrap().unwrap();
    repository.ask(good);
    repository.fetch().unwrap();
    assert_eq!(kinds(&seen), [Kind::Name, Kind::Secret]);

    let (wrong, _) = asker(|_| Some("wrong"));
    repository.ask(wrong);
    let Err(Error::Failed(text)) = repository.fetch() else {
        panic!("a wrong password was accepted");
    };
    assert!(text.contains("Authentication failed"), "{text}");

    let (nobody, seen) = asker(|_| None);
    repository.ask(nobody);
    assert_eq!(repository.fetch(), Err(Error::Cancelled));
    assert_eq!(kinds(&seen)[0], Kind::Name);
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

/// A server of the system that this user starts. It accepts only the key of
/// this test, from this computer, and only to read the one repository.
fn serve_ssh(place: &Path) -> Option<(Server, u16)> {
    let program = Path::new("/usr/sbin/sshd");
    let git = git::program()?;
    if !program.is_file() {
        return None;
    }
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    let port = port.local_addr().ok()?.port();
    let show = |name: &str| place.join(name).display().to_string();
    let settings = format!(
        "ListenAddress 127.0.0.1:{port}\nHostKey {}\nAuthorizedKeysFile {}\nPidFile none\n\
         StrictModes no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n\
         DisableForwarding yes\nForceCommand {} upload-pack {}\n",
        show("host"),
        show("key.pub"),
        git.display(),
        show("server.git"),
    );
    fs::write(place.join("sshd"), settings).unwrap();
    let child = Command::new(program)
        .args(["-D", "-e", "-f", &show("sshd")])
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let server = Server(child);
    let begin = Instant::now();
    while !answers(port) {
        if begin.elapsed() > Duration::from_secs(5) {
            return None;
        }
        thread::sleep(Duration::from_millis(20));
    }
    Some((server, port))
}

/// Linux can connect a free port with itself, so a connection alone does not
/// prove that a server is there.
fn answers(port: u16) -> bool {
    let Ok(mut stream) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)) else {
        return false;
    };
    let mut greeting = [0; 4];
    stream.set_read_timeout(Some(Duration::from_secs(1))).ok();
    stream.read_exact(&mut greeting).is_ok() && &greeting == b"SSH-"
}

fn asks_about_the_server_and_for_the_passphrase(place: &Place) {
    if !Path::new("/usr/sbin/sshd").is_file() {
        return eprintln!("skipped: there is no sshd");
    }
    for (name, phrase) in [("host", ""), ("key", "open")] {
        let arguments = ["-q", "-t", "ed25519", "-N", phrase, "-f", name];
        run("ssh-keygen", &place.0, &arguments);
    }
    let Some((_server, port)) = serve_ssh(&place.0) else {
        return eprintln!("skipped: sshd does not start for this user");
    };
    let show = |name: &str| place.0.join(name).display().to_string();
    let settings = format!(
        "Host *\nIdentityFile {}\nIdentitiesOnly yes\nIdentityAgent none\n\
         UserKnownHostsFile {}\nGlobalKnownHostsFile /dev/null\n\
         StrictHostKeyChecking ask\nAddKeysToAgent no\n",
        show("key"),
        show("known"),
    );
    fs::write(place.0.join("ssh-settings"), settings).unwrap();
    let address = format!("ssh://127.0.0.1:{port}/server.git");

    let (nobody, seen) = asker(|_| None);
    let refused = place.clone(&address, "ssh-refused", &nobody);
    assert_eq!(refused, Err(Error::Cancelled));
    assert_eq!(kinds(&seen), [Kind::Confirm]);

    let (good, seen) = asker(|kind| match kind {
        Kind::Confirm => Some("yes"),
        _ => Some("open"),
    });
    place.clone(&address, "ssh", &good).unwrap();
    let questions = seen.lock().unwrap().clone();
    assert!(questions[0].text.contains("fingerprint"), "{questions:?}");
    assert_eq!(kinds(&seen), [Kind::Confirm, Kind::Secret]);
    // The server is known now.
    place.clone(&address, "ssh-again", &good).unwrap();
    assert_eq!(kinds(&seen), [Kind::Secret]);
}
