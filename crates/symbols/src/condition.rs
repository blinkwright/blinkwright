//! Conditions such as `motor.duty > 0.9 && state != IDLE`, and messages with
//! values in them, such as `speed {motor.speed_rpm}`.

use crate::{
    Context, Error, Format, Frame, Program, Result, error, expression::Parser, types::Kind,
};

/// Both sides of these, from the weakest to the strongest. Within a level the
/// longer ones come first.
const OPERATORS: [&[&str]; 10] = [
    &["||"],
    &["&&"],
    &["|"],
    &["^"],
    &["&"],
    &["==", "!="],
    &["<=", ">=", "<", ">"],
    &["<<", ">>"],
    &["+", "-"],
    &["*", "/", "%"],
];
const DEEPEST: u32 = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Number {
    Whole(i64),
    Real(f64),
}

impl Number {
    fn is_true(self) -> bool {
        match self {
            Self::Whole(value) => value != 0,
            Self::Real(value) => value != 0.0,
        }
    }

    fn real(self) -> f64 {
        match self {
            Self::Whole(value) => value as f64,
            Self::Real(value) => value,
        }
    }

    fn whole(self, operator: &str) -> Result<i64> {
        match self {
            Self::Whole(value) => Ok(value),
            Self::Real(_) => error(format!("`{operator}` needs whole numbers")),
        }
    }
}

impl From<bool> for Number {
    fn from(value: bool) -> Self {
        Self::Whole(value.into())
    }
}

/// A chip with zeros everywhere. Finds wrong names without a real one.
struct Nothing {
    pc: u32,
    /// Its number.
    register: u16,
}

impl Context for Nothing {
    fn memory(&mut self, _: u32, data: &mut [u8]) -> bool {
        data.fill(0);
        true
    }

    fn register(&mut self, number: u16) -> Option<u32> {
        Some(if number == self.register { self.pc } else { 0 })
    }
}

impl Program {
    /// Whether a condition is true, seen from a function.
    pub fn condition(
        &self,
        text: &str,
        frame: Option<&Frame>,
        context: &mut dyn Context,
    ) -> Result<bool> {
        self.calculate(text, frame, context, false)
            .map(Number::is_true)
    }

    /// Replaces `{expression}` by its value. `{expression,hex}` and
    /// `{expression,bin}` choose the format, `{{` is a bracket.
    pub fn fill(&self, text: &str, frame: Option<&Frame>, context: &mut dyn Context) -> String {
        let part = |part: Part| match part {
            Part::Text(text) => text,
            Part::Value(expression, format) => self
                .shown(expression, format, frame, context, false)
                .unwrap_or_else(|error| format!("<{error}>")),
        };
        match parts(text) {
            Ok(parts) => parts.into_iter().map(part).collect(),
            Err(_) => text.into(),
        }
    }

    /// Finds mistakes in a condition before the program gets to the address.
    pub fn check_condition(&self, text: &str, address: Option<u32>) -> Result<()> {
        let (mut nothing, frame) = self.nowhere(address);
        self.calculate(text, frame.as_ref(), &mut nothing, true)
            .map(|_| ())
    }

    pub fn check_message(&self, text: &str, address: Option<u32>) -> Result<()> {
        let (mut nothing, frame) = self.nowhere(address);
        for part in parts(text)? {
            if let Part::Value(expression, format) = part {
                self.shown(expression, format, frame.as_ref(), &mut nothing, true)?;
            }
        }
        Ok(())
    }

    /// A variable that stays at one address. Needs no chip.
    pub fn fixed_place(&self, expression: &str) -> Result<crate::Place> {
        let place = self.place(expression, None, &mut self.nowhere(None).0)?;
        if place.is_fixed() {
            return Ok(place);
        }
        error("this needs a variable or an address that stays at one place")
    }

    fn nowhere(&self, address: Option<u32>) -> (Nothing, Option<Frame>) {
        let mut nothing = Nothing {
            pc: address.unwrap_or(0),
            register: self.architecture.pc(),
        };
        let frame = address.and_then(|_| self.innermost(&mut nothing));
        (nothing, frame)
    }

    fn calculate(
        &self,
        text: &str,
        frame: Option<&Frame>,
        context: &mut dyn Context,
        only_check: bool,
    ) -> Result<Number> {
        let mut calculation = Calculation {
            program: self,
            frame,
            context,
            rest: text.trim(),
            skipped: only_check.into(),
        };
        if calculation.rest.is_empty() {
            return error("the condition is empty");
        }
        let number = calculation.binary(0, 0)?;
        match calculation.rest {
            "" => Ok(number),
            rest if rest.starts_with('=') => error("use `==` to compare"),
            rest => error(format!("unexpected `{rest}`")),
        }
    }

    fn shown(
        &self,
        expression: &str,
        format: Format,
        frame: Option<&Frame>,
        context: &mut dyn Context,
        only_check: bool,
    ) -> Result<String> {
        match self.place(expression, frame, context) {
            Ok(place) => {
                let value = self.value(expression, &place, format, frame, context)?;
                Ok(value.text)
            }
            // More than one variable.
            Err(why) => match self.calculate(expression, frame, context, only_check) {
                Ok(Number::Real(value)) => Ok(format!("{value:.6}")),
                Ok(Number::Whole(value)) => Ok(match format {
                    Format::Automatic => value.to_string(),
                    Format::Hex => format!("{value:#x}"),
                    Format::Binary => format!("{value:#b}"),
                }),
                Err(_) => Err(why),
            },
        }
    }

    /// The value of a name inside an `enum`.
    fn named_value(&self, name: &str) -> Option<i64> {
        self.types.0.iter().find_map(|ty| match &ty.kind {
            Kind::Enum { values, .. } => {
                let found = values.iter().find(|(known, _)| known == name);
                found.map(|(_, value)| *value)
            }
            _ => None,
        })
    }
}

enum Part<'a> {
    Text(String),
    Value(&'a str, Format),
}

fn parts(text: &str) -> Result<Vec<Part<'_>>> {
    let mut parts = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while let Some(letter) = rest.chars().next() {
        rest = &rest[letter.len_utf8()..];
        match letter {
            '{' | '}' if rest.starts_with(letter) => {
                rest = &rest[1..];
                plain.push(letter);
            }
            '{' => {
                let Some((inside, after)) = rest.split_once('}') else {
                    return error("`}` is missing in the message");
                };
                rest = after;
                let (expression, format) = match inside.rsplit_once(',') {
                    None => (inside, Format::Automatic),
                    Some((expression, "hex")) => (expression, Format::Hex),
                    Some((expression, "bin")) => (expression, Format::Binary),
                    Some((_, other)) => {
                        return error(format!("`{other}` is not a format; write `hex` or `bin`"));
                    }
                };
                if !plain.is_empty() {
                    parts.push(Part::Text(std::mem::take(&mut plain)));
                }
                parts.push(Part::Value(expression.trim(), format));
            }
            letter => plain.push(letter),
        }
    }
    if !plain.is_empty() {
        parts.push(Part::Text(plain));
    }
    Ok(parts)
}

struct Calculation<'a> {
    program: &'a Program,
    frame: Option<&'a Frame>,
    context: &'a mut dyn Context,
    rest: &'a str,
    /// Above zero, the text is only checked: the result does not depend on it,
    /// as after `false &&`.
    skipped: u32,
}

impl<'a> Calculation<'a> {
    fn advance(&mut self, count: usize) {
        self.rest = self.rest[count..].trim_start();
    }

    fn operator(&self, level: usize) -> Option<&'static str> {
        // `a & b` starts like `a && b`, and `a < b` like `a << b`.
        let next = OPERATORS
            .iter()
            .flat_map(|all| all.iter())
            .filter(|operator| self.rest.starts_with(**operator))
            .max_by_key(|operator| operator.len())?;
        OPERATORS[level].contains(next).then_some(*next)
    }

    fn binary(&mut self, level: usize, depth: u32) -> Result<Number> {
        if level == OPERATORS.len() {
            return self.unary(depth);
        }
        let mut left = self.binary(level + 1, depth)?;
        while let Some(operator) = self.operator(level) {
            self.advance(operator.len());
            let decided = match operator {
                "&&" => !left.is_true(),
                "||" => left.is_true(),
                _ => false,
            };
            self.skipped += u32::from(decided);
            let right = self.binary(level + 1, depth);
            self.skipped -= u32::from(decided);
            left = self.combine(operator, left, right?)?;
        }
        Ok(left)
    }

    fn combine(&self, operator: &str, left: Number, right: Number) -> Result<Number> {
        use Number::{Real, Whole};
        Ok(match operator {
            "&&" => (left.is_true() && right.is_true()).into(),
            "||" => (left.is_true() || right.is_true()).into(),
            "|" | "^" | "&" | "<<" | ">>" | "%" => {
                let (a, b) = (left.whole(operator)?, right.whole(operator)?);
                Whole(match operator {
                    "|" => a | b,
                    "^" => a ^ b,
                    "&" => a & b,
                    "<<" => a.wrapping_shl(b as u32),
                    ">>" => a.wrapping_shr(b as u32),
                    _ => match a.checked_rem(b) {
                        Some(value) => value,
                        None => self.by_zero()?,
                    },
                })
            }
            "==" | "!=" | "<=" | ">=" | "<" | ">" => {
                let order = match (left, right) {
                    (Whole(a), Whole(b)) => Some(a.cmp(&b)),
                    _ => left.real().partial_cmp(&right.real()),
                };
                match operator {
                    "==" => order.is_some_and(|o| o.is_eq()),
                    "!=" => order.is_none_or(|o| o.is_ne()),
                    "<=" => order.is_some_and(|o| o.is_le()),
                    ">=" => order.is_some_and(|o| o.is_ge()),
                    "<" => order.is_some_and(|o| o.is_lt()),
                    _ => order.is_some_and(|o| o.is_gt()),
                }
                .into()
            }
            _ => match (left, right) {
                (Whole(a), Whole(b)) => Whole(match operator {
                    "+" => a.wrapping_add(b),
                    "-" => a.wrapping_sub(b),
                    "*" => a.wrapping_mul(b),
                    _ => match a.checked_div(b) {
                        Some(value) => value,
                        None => self.by_zero()?,
                    },
                }),
                _ => {
                    let (a, b) = (left.real(), right.real());
                    Real(match operator {
                        "+" => a + b,
                        "-" => a - b,
                        "*" => a * b,
                        _ => a / b,
                    })
                }
            },
        })
    }

    fn by_zero(&self) -> Result<i64> {
        if self.skipped > 0 {
            return Ok(0);
        }
        error("division by zero")
    }

    fn unary(&mut self, depth: u32) -> Result<Number> {
        if depth > DEEPEST {
            return error("the expression is too deep");
        }
        if self.rest.starts_with('!') && !self.rest.starts_with("!=") {
            self.advance(1);
            return Ok((!self.unary(depth + 1)?.is_true()).into());
        }
        if self.rest.starts_with('-') {
            self.advance(1);
            return Ok(match self.unary(depth + 1)? {
                Number::Whole(value) => Number::Whole(value.wrapping_neg()),
                Number::Real(value) => Number::Real(-value),
            });
        }
        if self.rest.starts_with('~') {
            self.advance(1);
            return Ok(Number::Whole(!self.unary(depth + 1)?.whole("~")?));
        }
        if self.rest.starts_with(|c: char| c.is_ascii_digit()) {
            return self.literal();
        }
        if let Some(letter) = letter(self.rest) {
            self.advance(3);
            return Ok(Number::Whole(letter));
        }
        match self.variable() {
            Err(_) if self.rest.starts_with('(') => {
                self.advance(1);
                let number = self.binary(0, depth + 1)?;
                if !self.rest.starts_with(')') {
                    return error("`)` is missing");
                }
                self.advance(1);
                Ok(number)
            }
            Err(error) => {
                let allowed = |c: char| c.is_alphanumeric() || c == '_';
                let end = self.rest.find(|c| !allowed(c)).unwrap_or(self.rest.len());
                let value = match &self.rest[..end] {
                    "true" => Some(1),
                    "false" => Some(0),
                    name => self.program.named_value(name),
                };
                self.advance(if value.is_some() { end } else { 0 });
                value.map(Number::Whole).ok_or(error)
            }
            number => number,
        }
    }

    fn literal(&mut self) -> Result<Number> {
        let hex = self.rest.starts_with("0x") || self.rest.starts_with("0X");
        let mut before = ' ';
        let end = self.rest.find(|c: char| {
            let sign = !hex && matches!(before, 'e' | 'E') && matches!(c, '+' | '-');
            before = c;
            !(c.is_alphanumeric() || c == '.' || sign)
        });
        let text = &self.rest[..end.unwrap_or(self.rest.len())];
        self.advance(text.len());
        let digits = text.trim_end_matches(['u', 'U', 'l', 'L']);
        let number = if hex {
            let number = u64::from_str_radix(&digits[2..], 16).ok();
            number.map(|value| Number::Whole(value as i64))
        } else if let Some(binary) = digits.strip_prefix("0b") {
            i64::from_str_radix(binary, 2).ok().map(Number::Whole)
        } else {
            let whole = digits.parse().ok().map(Number::Whole);
            let real = text.trim_end_matches(['f', 'F', 'l', 'L']);
            whole.or_else(|| real.parse().ok().map(Number::Real))
        };
        number.ok_or_else(|| Error(format!("`{text}` is not a number")))
    }

    fn variable(&mut self) -> Result<Number> {
        let mut nothing = Nothing { pc: 0, register: 0 };
        let context: &mut dyn Context = if self.skipped > 0 {
            &mut nothing
        } else {
            &mut *self.context
        };
        let mut parser = Parser::new(self.program, self.frame, context, self.rest);
        let place = parser.unary(0)?;
        let used = self.rest.len() - parser.rest.len();
        let program = self.program;
        let number = if let Kind::Float = program.kind_of(&place) {
            let bytes = program.bytes(&place, self.frame, context)?;
            bytes.map(|bytes| Number::Real(program.number_in(&place, &bytes).unwrap_or(0.0)))
        } else {
            let value = program.integer(&place, self.frame, context)?;
            value.map(Number::Whole)
        };
        let number = match number {
            Some(number) => number,
            // The compiler keeps it only in some places.
            None if self.skipped > 0 => Number::Whole(0),
            None => return error("a variable of it is not available here"),
        };
        self.advance(used);
        Ok(number)
    }
}

/// `'a'`
fn letter(text: &str) -> Option<i64> {
    match text.as_bytes() {
        [b'\'', letter, b'\'', ..] => Some((*letter).into()),
        _ => None,
    }
}
