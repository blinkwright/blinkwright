//! Breakpoints and watchpoints: what the clients want, and what the chip has.

use api::{Event, SetBreakpoints, SetWatchpoints};

use super::Worker;
use crate::{
    Result,
    breakpoints::{DataPlan, Plan, usable},
    rules::Hits,
    server::ClientId,
};

impl Worker {
    pub(super) fn set_breakpoints(
        &mut self,
        client: ClientId,
        wanted: &SetBreakpoints,
    ) -> Result<Vec<api::Breakpoint>> {
        self.load_program();
        let takes = self.temporary.contains(&client);
        let changed = self.breakpoints.change_for(client, takes, |all| {
            all.set_lines(wanted.file.clone(), wanted.lines.clone())
        });
        if changed {
            let file = wanted.file.file_name().unwrap_or_default();
            let what = format!("changed the breakpoints in {}", file.to_string_lossy());
            self.tell_action(client, what);
        }
        self.apply_breakpoints()
    }

    pub(super) fn set_watchpoints(
        &mut self,
        client: ClientId,
        wanted: &SetWatchpoints,
    ) -> Result<Vec<api::WatchpointStatus>> {
        self.load_program();
        let takes = self.temporary.contains(&client);
        let changed = self.breakpoints.change_for(client, takes, |all| {
            all.set_data(wanted.watchpoints.clone())
        });
        if changed {
            self.tell_action(client, "changed the watched variables".into());
        }
        self.apply_watchpoints()
    }

    /// Brings the chip in line with the wanted breakpoints.
    pub(super) fn apply_breakpoints(&mut self) -> Result<Vec<api::Breakpoint>> {
        let wanted = self.wanted_plan().addresses;
        if let Some(session) = &mut self.session {
            session.set_breakpoints(wanted)?;
        }
        let plan = self.plan();
        self.tell(&Event::Breakpoints(plan.breakpoints.clone()));
        self.tell(&Event::Slots(self.slots()));
        Ok(plan.breakpoints)
    }

    pub(super) fn apply_watchpoints(&mut self) -> Result<Vec<api::WatchpointStatus>> {
        let plan = self.plan_data();
        if let Some(session) = &mut self.session {
            session.set_watchpoints(&self.program, plan.watched)?;
        }
        self.tell(&Event::Watchpoints(plan.watchpoints.clone()));
        self.tell(&Event::Slots(self.slots()));
        Ok(plan.watchpoints)
    }

    pub(super) fn wanted_plan(&self) -> Plan {
        let program = self.loaded.is_some().then_some(&self.program);
        let limit = self.session.as_ref().map(|session| session.limit);
        self.breakpoints.plan(program, limit, &self.hits())
    }

    /// Without what the probe has refused.
    pub(super) fn plan(&self) -> Plan {
        let mut plan = self.wanted_plan();
        if let Some(session) = &self.session {
            plan.refuse(&session.refused);
        }
        plan
    }

    pub(super) fn plan_data(&self) -> DataPlan {
        let limits = self.session.as_ref().map(|session| session.watch_limits);
        self.breakpoints
            .plan_data(&self.program, limits, &self.hits())
    }

    pub(super) fn hits(&self) -> Hits {
        let session = self.session.as_ref();
        session.map_or_else(Hits::new, |session| session.hits.clone())
    }

    pub(super) fn tell_breakpoints(&mut self) {
        self.tell(&Event::Breakpoints(self.plan().breakpoints));
        self.tell(&Event::Watchpoints(self.plan_data().watchpoints));
        self.tell(&Event::Slots(self.slots()));
    }

    pub(super) fn slots(&self) -> Option<api::Slots> {
        let session = self.session.as_ref()?;
        let watched = self.plan_data().watched;
        Some(api::Slots {
            lines_used: self.plan().addresses.len(),
            lines: usable(session.limit),
            variables_used: watched.iter().map(|one| one.parts.len()).sum(),
            variables: session.watch_limits.count,
        })
    }
}
