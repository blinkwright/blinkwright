//! Whether the radio goes on at a breakpoint.

use project::Project;
use symbols::Program;

use crate::{Result, error};

pub(crate) const SWITCH_OFF: &str = "Or switch off to keep the radio alive under Project \
                                     settings → Build and start, or with `blinkwright radio off`";
pub(crate) const STOPPED: &str = "The radio stopped too: this J-Link cannot keep it alive on this \
                                  chip. For a Cortex-M33, such as in an nRF54L, SEGGER supports \
                                  it only with some models, and not with the probe on the \
                                  nRF54L15-DK. Debugging works as usual";
/// Belongs to SEGGER's monitor, in every program that has it.
const MONITOR: &str = "JLINK_MONITOR_OnEnter";

/// Whether the probe has to use the monitor inside the program. Without it, the
/// library would stop the radio without a word.
pub(crate) fn monitor(project: &Project, program: &Program) -> Result<bool> {
    // The emulated chip has no radio.
    if !project.debug.keep_radio || project.debug.probe == "emulator" {
        return Ok(false);
    }
    if program.symbol(MONITOR).is_some() {
        return Ok(true);
    }
    error(format!(
        "The radio cannot stay alive at a breakpoint: the program lacks SEGGER's monitor. In a \
         project of Zephyr, build again, and `blinkwright radio on` adds it if it is missing. In \
         others, add the files of SEGGER's Monitor Mode Debugging. {SWITCH_OFF}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_the_program_lacks() {
        let mut project = Project::default();
        assert!(!monitor(&project, &Program::empty()).unwrap());
        project.debug.keep_radio = true;
        let problem = monitor(&project, &Program::empty()).unwrap_err();
        assert!(problem.0.contains("blinkwright radio on"));
        project.debug.probe = "emulator".into();
        assert!(!monitor(&project, &Program::empty()).unwrap());
    }
}
