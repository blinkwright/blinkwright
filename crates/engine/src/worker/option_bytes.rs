//! Option bytes of an STM32.

use api::{OptionBytes, OptionChange, OptionPlan, SetOptionBytes};

use super::Worker;
use crate::{Result, error, option_plan, options, session::Session};

impl Worker {
    /// Everything that changes option bytes comes through here.
    pub(super) fn session_with_options(&mut self, to_change: bool) -> Result<&mut Session> {
        let Some(session) = &mut self.session else {
            return error("no chip is connected");
        };
        if session.connection.saved {
            return error("a saved state does not contain the option bytes");
        }
        if to_change && !session.core.probe.can_set_options() {
            return error(
                "option bytes can be changed only on a real STM32, with an ST-LINK or a J-Link",
            );
        }
        Ok(session)
    }

    pub(super) fn option_bytes(&mut self) -> Result<OptionBytes> {
        let session = self.session_with_options(false)?;
        options::read(&mut *session.core.probe)
    }

    pub(super) fn plan_option_bytes(&mut self, changes: &[OptionChange]) -> Result<OptionPlan> {
        let session = self.session_with_options(true)?;
        let (_, plan) = options::plan(&mut *session.core.probe, changes)?;
        Ok(plan)
    }

    pub(super) fn set_option_bytes(&mut self, wanted: &SetOptionBytes) -> Result<OptionBytes> {
        let session = self.session_with_options(true)?;
        let (now, plan) = options::plan(&mut *session.core.probe, &wanted.changes)?;
        option_plan::check_yes(&plan, &wanted.confirm, wanted.erase)?;
        self.debugs = true;
        self.busy(if plan.erases {
            "Erasing the flash and changing the option bytes"
        } else {
            "Changing the option bytes"
        });
        let session = self.session_with_options(true)?;
        let after = options::write(&mut *session.core.probe, &now, &plan);
        session.forget_points();
        // The chip was reset, even if something went wrong.
        let state = self.control(|session, program| {
            session.catch_faults(program)?;
            session.reset(program, false)
        });
        let breakpoints = self.apply_breakpoints();
        let watchpoints = self.apply_watchpoints();
        let after = after?;
        state?;
        breakpoints?;
        watchpoints?;
        Ok(after)
    }
}
