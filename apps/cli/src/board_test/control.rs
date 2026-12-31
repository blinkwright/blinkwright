//! Steps, and breakpoints that do more than stop.

use super::*;

const NO_LINE: &str = "the start has no line";
const NOT_BUSY: &str = "no code is known that runs often";

/// In Stop, an STM32 switches its debugger off if nothing was done against it,
/// and its memory answers with zeros.
pub fn stop(test: &mut Test) -> Result<Outcome, String> {
    const WISH: &str = "stop_now";
    const TICKS: &str = "ticks_ms";
    let skipped = |why: &str| Ok(Outcome::Skipped(why.into()));
    let chip = test.session.call(GetStatus {})?.chip;
    if !chip.starts_with("STM32") || is_emulated(test.connection.as_ref()) {
        return skipped("only a real STM32 has Stop");
    }
    if !test.has(WISH)? || !test.has(TICKS)? {
        return skipped("the program has no `stop_now` or no `ticks_ms`");
    }
    let wish = |value: &str| {
        test.session.call(Assign {
            expression: WISH.into(),
            value: value.into(),
            frame: 0,
        })
    };
    let is_awake = || match test.session.client.call(&evaluate(WISH.into())) {
        Ok(_) => Ok(true),
        Err(failure) if failure.code == Failure::ASLEEP => Ok(false),
        Err(failure) => Err(format!("the connection was lost: {}", failure.message)),
    };
    let watch = |expressions| SetWatch {
        expressions,
        rate: 200,
        format: Format::Automatic,
    };

    test.halted()?;
    wish("1")?;
    test.session.call(Run {})?;
    let begin = Instant::now();
    while is_awake()? {
        if begin.elapsed() > STEP_TIME {
            return Err("the program does not go into Stop".into());
        }
    }
    test.session.forget_events();
    test.session.call(watch(vec![WISH.into()]))?;
    let (mut refused, mut read) = (0, 0);
    let end = Instant::now() + 2 * WHILE;
    while let Some(event) = test.session.event(Some(end))? {
        let points = match event {
            Event::Samples(samples) => samples.points,
            Event::State(State::Disconnected) => return Err("the connection was lost".into()),
            _ => continue,
        };
        for point in points {
            match point.values[0] {
                None => refused += 1,
                Some(1.0) => read += 1,
                Some(value) => return Err(format!("`{WISH}` seems to be {value} in Stop")),
            }
        }
    }
    test.session.call(watch(Vec::new()))?;
    if refused == 0 {
        return Err("all values were read, so the program was not in Stop".into());
    }

    let place = place(&test.halted()?);
    let value = test.session.call(evaluate(WISH.into()))?.text;
    if value != "1" {
        return Err(format!("`{WISH}` is {value} after a halt in Stop"));
    }
    wish("0")?;
    let ticks = || {
        test.session
            .call(evaluate(TICKS.into()))
            .map(|one| one.text)
    };
    let before = ticks()?;
    test.run_on()?;
    if ticks()? == before {
        return Err("the program does not go on after Stop".into());
    }
    // Its clocks are slow now.
    test.session.call(Reset {
        halt: false,
        exact: false,
    })?;
    Ok(Outcome::Passed(format!(
        "the connection stays, {refused} of {} live values refused and none wrong, halted in \
         {place}",
        refused + read
    )))
}

/// Into a function, out of it again, and on to a line.
pub fn steps(test: &mut Test) -> Result<Outcome, String> {
    if test.start_line().is_none() {
        return Ok(Outcome::Skipped(NO_LINE.into()));
    }
    let begin = test.go_to_start()?;
    let depth = test.functions()?.len();
    let Some((_, inside)) = test.enter(|_, _| Ok(true))? else {
        return Ok(Outcome::Skipped("the start calls no function".into()));
    };
    let functions = test.functions()?;
    if functions.len() <= depth || functions.get(1) != begin.function.as_ref() {
        let functions = functions.join(" < ");
        return Err(format!("the way to {} is {functions}", place(&inside)));
    }
    let back = test.step(StepKind::Out)?;
    if back.function != begin.function || test.functions()?.len() != depth {
        let place = place(&back);
        return Err(format!("a step out of {functions:?} ends in {place}"));
    }
    let next = test.step(StepKind::Over)?;
    let Some(Location { file, line }) = next.location.filter(|_| next.function == begin.function)
    else {
        return Ok(Outcome::Skipped("the start has too few lines".into()));
    };
    test.go_to_start()?;
    test.session.forget_events();
    test.session.call(RunTo { file, line })?;
    let stop = test.wait()?;
    let found = stop.location.as_ref().map(|one| one.line);
    if stop.reason != Reason::Step || found != Some(line) {
        let state = describe(&State::Halted(stop));
        return Err(format!("wanted to run to line {line}, got {state}"));
    }
    Ok(Outcome::Passed(format!(
        "into {} and out again, and on to line {line}",
        place(&inside)
    )))
}

/// Stops only when a condition is true, and after so many times.
pub fn conditions(test: &mut Test) -> Result<Outcome, String> {
    const SKIPPED: u32 = 5;
    let (Some(at), Some(variable)) = (test.busy_line.clone(), &test.changing) else {
        return Ok(Outcome::Skipped(NOT_BUSY.into()));
    };
    let name = variable.name.clone();
    test.halted()?;
    let hits = || -> Result<u32, String> {
        let all = test.session.call(ListBreakpoints {})?;
        Ok(all.first().map_or(0, |one| one.hits))
    };
    let result = (|| {
        test.set_rule(&at, when(&format!("{name} != {name}"), 0))?;
        test.run_on()
            .map_err(|error| format!("a condition was false, but {error}"))?;
        test.halted()?;
        if hits()? != 0 {
            return Err("a false condition was counted".into());
        }

        let before = test.number(&name)?;
        test.set_rule(&at, when(&format!("{name} != {before}"), 0))?;
        test.run_to_breakpoint()?;
        let after = test.number(&name)?;
        if after == before {
            return Err(format!("stopped although {name} is still {before}"));
        }

        test.set_rule(&at, when("", SKIPPED))?;
        test.run_to_breakpoint()?;
        match hits()? {
            hits if hits == SKIPPED + 1 => Ok((before, after)),
            hits => Err(format!("stopped at the time {hits}, not {}", SKIPPED + 1)),
        }
    })();
    test.session.set_lines(&at.file, Vec::new())?;
    let (before, after) = result?;
    Ok(Outcome::Passed(format!(
        "when {name} changed from {before} to {after}, and after {SKIPPED} times"
    )))
}

fn when(condition: &str, skip: u32) -> Rule {
    Rule {
        condition: condition.into(),
        skip,
        message: String::new(),
    }
}

/// Prints the value of a variable at a line, and the program goes on.
pub fn messages(test: &mut Test) -> Result<Outcome, String> {
    const ENOUGH: usize = 5;
    let (Some(at), Some(variable)) = (test.busy_line.clone(), &test.changing) else {
        return Ok(Outcome::Skipped(NOT_BUSY.into()));
    };
    let name = variable.name.clone();
    test.halted()?;
    let rule = Rule {
        message: format!("now {{{name}}}"),
        ..Rule::default()
    };
    let collect = || {
        let mut texts = Vec::new();
        let end = Instant::now() + STEP_TIME;
        while texts.len() < ENOUGH {
            match test.session.event(Some(end))? {
                Some(Event::Messages(all)) => texts.extend(all.into_iter().map(|one| one.text)),
                Some(Event::State(state @ State::Halted(_))) => {
                    return Err(format!("the program stopped: {}", describe(&state)));
                }
                Some(_) => {}
                None => return Err(format!("only {} messages arrived", texts.len())),
            }
        }
        Ok(texts)
    };
    let result = test.set_rule(&at, rule).and_then(|()| {
        test.session.forget_events();
        test.session.call(Run {})?;
        collect()
    });
    test.halted()?;
    test.session.set_lines(&at.file, Vec::new())?;
    let texts = result?;
    let is_right = |text: &String| {
        let number = text
            .strip_prefix("now ")
            .and_then(|rest| rest.split(' ').next());
        number.is_some_and(|number| number.parse::<f64>().is_ok())
    };
    if let Some(wrong) = texts.iter().find(|text| !is_right(text)) {
        return Err(format!("got the message `{wrong}`"));
    }
    test.run_on()?;
    Ok(Outcome::Passed(format!("`{}` and others", texts[0])))
}

/// Each breakpoint tells whether it is there, also if the chip has no place left.
pub fn places(test: &mut Test) -> Result<Outcome, String> {
    const FAR: u32 = 1_000_000;
    let (Some(start), Some(stop)) = (test.start_line(), &test.start) else {
        return Ok(Outcome::Skipped(NO_LINE.into()));
    };
    test.halted()?;
    let address = format!("{:#x}", stop.address);
    let code = test.session.call(GetAssembly { place: address })?;
    let mut lines: Vec<u32> = lines_of(&code.instructions)
        .iter()
        .map(|one| one.line)
        .collect();
    lines.sort_unstable();
    let slots = || {
        let slots = test.session.call(GetSlots {})?;
        slots.ok_or_else(|| "the chip does not tell its places".to_owned())
    };
    let set = |lines: &[u32]| {
        let lines = lines.iter().map(|line| (*line).into()).collect();
        test.session.set_lines(&start.file, lines)
    };
    let before = slots()?;
    let result = (|| {
        let two = set(&[start.line, FAR])?;
        let states: Vec<_> = two.iter().map(|one| &one.state).collect();
        let [BreakpointState::Ready { .. }, BreakpointState::NoCode] = states[..] else {
            return Err(format!("a line and one behind the end are {states:?}"));
        };
        let used = slots()?.lines_used;
        if used != before.lines_used + 1 {
            return Err(format!("one breakpoint takes {used} places"));
        }
        let limit = before.lines;
        let all = set(&lines)?;
        let refused = all
            .iter()
            .filter(|one| matches!(one.state, BreakpointState::NoSlot { .. }));
        let (refused, used) = (refused.count(), slots()?.lines_used);
        if used > limit || (refused > 0 && used < limit) {
            return Err(format!(
                "{used} of {limit} places are taken, and {refused} lines have none"
            ));
        }
        Ok((used, limit, refused))
    })();
    set(&[])?;
    let (used, limit, refused) = result?;
    if slots()?.lines_used != before.lines_used {
        return Err("a place stays taken without its breakpoint".into());
    }
    Ok(Outcome::Passed(format!(
        "{} lines take {used} of {limit} places, {refused} have none",
        lines.len()
    )))
}

impl Test<'_> {
    pub(super) fn start_line(&self) -> Option<Location> {
        self.start.as_ref()?.location.clone()
    }

    /// Lets the program begin again, until it is where it stopped at first.
    pub(super) fn go_to_start(&self) -> Result<Stop, String> {
        let Location { file, line } = self.start_line().ok_or(NO_LINE)?;
        self.halted()?;
        self.session.set_lines(&file, vec![line.into()])?;
        let result = self
            .session
            .call(Reset {
                halt: true,
                exact: false,
            })
            .and_then(|_| self.run_to_breakpoint());
        self.session.set_lines(&file, Vec::new())?;
        result
    }

    fn run_to_breakpoint(&self) -> Result<Stop, String> {
        self.session.forget_events();
        self.session.call(Run {})?;
        let stop = self.wait()?;
        if stop.reason != Reason::Breakpoint {
            return Err(format!("got {}", describe(&State::Halted(stop))));
        }
        Ok(stop)
    }

    pub(super) fn step(&self, kind: StepKind) -> Result<Stop, String> {
        self.session.forget_events();
        self.session.call(Step { kind })?;
        let stop = self.wait()?;
        if stop.reason != Reason::Step {
            let state = describe(&State::Halted(stop));
            return Err(format!("{kind:?} ended wrong: {state}"));
        }
        Ok(stop)
    }

    /// Steps from the start into the first function that is wanted. Returns the
    /// last stop before it, and the one in it.
    pub(super) fn enter(
        &self,
        is_wanted: impl Fn(&Stop, &Stop) -> Result<bool, String>,
    ) -> Result<Option<(Stop, Stop)>, String> {
        const STEPS: usize = 30;
        let mut before = self.halted()?;
        let own = before.function.clone();
        for _ in 0..STEPS {
            let stop = self.step(StepKind::Into)?;
            if stop.function == own {
                before = stop;
            } else if is_wanted(&before, &stop)? {
                return Ok(Some((before, stop)));
            } else {
                before = self.step(StepKind::Out)?;
            }
        }
        Ok(None)
    }

    fn functions(&self) -> Result<Vec<String>, String> {
        let frames = self.session.call(GetStack {})?;
        Ok(frames.into_iter().map(|one| one.function).collect())
    }

    fn set_rule(&self, at: &Location, rule: Rule) -> Result<(), String> {
        let line = at.line;
        let set = self
            .session
            .set_lines(&at.file, vec![LineBreakpoint { line, rule }])?;
        match set.first().map(|one| &one.state) {
            Some(BreakpointState::Ready { .. }) => Ok(()),
            state => Err(format!("it was not set: {state:?}")),
        }
    }

    pub(super) fn number(&self, expression: &str) -> Result<f64, String> {
        let value = self.session.call(evaluate(expression.into()))?;
        value
            .number
            .ok_or_else(|| format!("{expression} is no number but {}", value.text))
    }
}
