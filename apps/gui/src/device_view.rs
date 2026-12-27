//! Sends the update of a Zephyr project to a running device, over its serial
//! port or Bluetooth, and without a debug probe.

use crate::busy::busy;
use api::{
    BluetoothDevice, DeviceUpdate, GetUpdateWays, ImageRole, ListBluetooth, ListDeviceImages,
    ListImages, ListPorts, PortEntry, ProgramImage, TakeUpdates, UpdateDevice, UpdateProgress,
    UpdateStep, UpdateWays,
};
use gpui_kit::{
    component::{
        Disableable as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        progress::Progress,
        v_flex,
    },
    *,
};
use project::size::bytes;

use crate::{
    debug::Session,
    pages::{self, Page, facts, shows_details},
    preferences::controls::muted,
    question::{Tone, note},
    workbench::Workbench,
};

pub(crate) struct DeviceView {
    session: Entity<Session>,
    workbench: WeakEntity<Workbench>,
    /// The options of the project changed, so it is built next.
    prepared: bool,
    /// `None` until both are known.
    update: Option<Option<ProgramImage>>,
    ports: Option<Vec<PortEntry>>,
    ways: UpdateWays,
    /// Found over Bluetooth. `None` until somebody looked, because the first
    /// look brings a question of macOS.
    nearby: Option<Vec<BluetoothDevice>>,
    looks_around: bool,
    /// Empty for that of the project.
    port: String,
    on_trial: bool,
    runs: bool,
    stops: bool,
    done: Option<DeviceUpdate>,
    problem: Option<String>,
    _changes: Subscription,
}

/// The view belongs to the workbench, so an update goes on while its page is
/// closed.
pub(crate) fn new(workbench: &Entity<Workbench>, cx: &mut App) -> Entity<DeviceView> {
    let session = workbench.read(cx).session.clone();
    let workbench = workbench.downgrade();
    cx.new(|cx| DeviceView {
        _changes: cx.observe(&session, |_, _, cx| cx.notify()),
        session,
        workbench,
        prepared: false,
        update: None,
        ports: None,
        ways: UpdateWays::default(),
        nearby: None,
        looks_around: false,
        port: String::new(),
        on_trial: false,
        runs: false,
        stops: false,
        done: None,
        problem: None,
    })
}

pub(crate) fn open(view: &Entity<DeviceView>, window: &mut Window, cx: &mut App) {
    view.update(cx, |view, cx| {
        if !view.runs {
            (view.done, view.problem) = (None, None);
            view.load(cx);
        }
    });
    let content = view.clone();
    pages::open(window, cx, move |dialog, _, _| {
        dialog
            .w(pages::WIDTH)
            .centered()
            .p_0()
            .close_button(false)
            .on_ok(|_, _, _| false)
            .child(content.clone())
    });
}

/// What happens now, in words for those who never saw a bootloader.
fn words(progress: UpdateProgress) -> (&'static str, &'static str) {
    match progress.step {
        UpdateStep::Comparing => ("Asking the device what it has", ""),
        UpdateStep::Sending => (
            "Sending the new program",
            "The old one still runs. If the connection breaks now, nothing is lost.",
        ),
        UpdateStep::Preparing => ("Telling the bootloader about the new program", ""),
        UpdateStep::Restarting => (
            "The device restarts and installs the new program",
            "This can take a minute. Do not take its power away.",
        ),
        UpdateStep::Keeping => ("The new program runs. Telling the device to keep it", ""),
    }
}

impl DeviceView {
    fn load(&mut self, cx: &mut Context<Self>) {
        let answer = |this: &mut Self,
                      result: Result<Vec<ProgramImage>, api::Failure>,
                      cx: &mut Context<Self>| {
            match result {
                Ok(images) => {
                    let is_update =
                        |one: &ProgramImage| one.role == ImageRole::Program && one.update.is_some();
                    this.update = Some(images.into_iter().find(is_update));
                    this.prepared &= this.update == Some(None);
                }
                Err(failure) => this.problem = Some(failure.message),
            }
            cx.notify();
        };
        crate::debug::ask(&self.session.clone(), ListImages {}, answer, cx);
        self.look_for_ports(cx);
        self.look_for_ways(cx);
    }

    fn look_for_ways(&mut self, cx: &mut Context<Self>) {
        let answer =
            |this: &mut Self, result: Result<UpdateWays, api::Failure>, cx: &mut Context<Self>| {
                this.ways = result.unwrap_or_default();
                cx.notify();
            };
        crate::debug::ask(&self.session.clone(), GetUpdateWays {}, answer, cx);
    }

    pub(crate) fn look_around(&mut self, cx: &mut Context<Self>) {
        let answer = |this: &mut Self,
                      result: Result<Vec<BluetoothDevice>, api::Failure>,
                      cx: &mut Context<Self>| {
            this.looks_around = false;
            match result {
                Ok(devices) => this.found_nearby(devices, cx),
                Err(failure) => this.problem = Some(failure.message),
            }
            cx.notify();
        };
        (self.problem, self.looks_around) = (None, true);
        crate::debug::ask(&self.session.clone(), ListBluetooth {}, answer, cx);
        cx.notify();
    }

    pub(crate) fn found_nearby(&mut self, devices: Vec<BluetoothDevice>, cx: &mut Context<Self>) {
        // Only one that says so itself is chosen without a question.
        let mut sure = devices.iter().filter(|device| device.takes_updates);
        if let (Some(only), None) = (sure.next(), sure.next()) {
            self.port.clone_from(&only.port);
        }
        self.nearby = Some(devices);
        cx.notify();
    }

    /// Everything that an update can go to.
    fn devices(&self) -> Vec<PortEntry> {
        let near = self.nearby.iter().flatten().map(|device| PortEntry {
            id: device.port.clone(),
            name: match device.name.as_str() {
                "" => "Bluetooth: device without a name".into(),
                name => format!("Bluetooth: {name}"),
            },
        });
        self.ports.iter().flatten().cloned().chain(near).collect()
    }

    fn look_for_ports(&mut self, cx: &mut Context<Self>) {
        let answer = |this: &mut Self,
                      result: Result<Vec<PortEntry>, api::Failure>,
                      cx: &mut Context<Self>| {
            match result {
                Ok(ports) => {
                    // With only one, there is nothing to choose.
                    if let [only] = ports.as_slice() {
                        this.port.clone_from(&only.id);
                    }
                    this.ports = Some(ports);
                }
                Err(failure) => this.problem = Some(failure.message),
            }
            cx.notify();
        };
        crate::debug::ask(&self.session.clone(), ListPorts {}, answer, cx);
    }

    pub(crate) fn send(&mut self, cx: &mut Context<Self>) {
        let answer = |this: &mut Self,
                      result: Result<DeviceUpdate, api::Failure>,
                      cx: &mut Context<Self>| {
            (this.runs, this.stops) = (false, false);
            match result {
                Ok(done) => this.done = Some(done),
                Err(failure) => this.problem = Some(failure.message),
            }
            cx.notify();
        };
        (self.problem, self.done, self.runs) = (None, None, true);
        let request = UpdateDevice {
            port: self.port.clone(),
            baud: None,
            file: String::new(),
            on_trial: self.on_trial,
        };
        crate::debug::ask(&self.session.clone(), request, answer, cx);
        cx.notify();
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        let answer = |this: &mut Self,
                      result: Result<Vec<api::DeviceImage>, api::Failure>,
                      cx: &mut Context<Self>| {
            match (result, &mut this.done) {
                (Ok(images), Some(done)) => {
                    done.kept = images.iter().any(|one| one.runs && one.confirmed);
                }
                (Ok(_), None) => {}
                (Err(failure), _) => this.problem = Some(failure.message),
            }
            cx.notify();
        };
        self.problem = None;
        let request = ListDeviceImages {
            port: self.port.clone(),
            baud: None,
            keep: true,
        };
        crate::debug::ask(&self.session.clone(), request, answer, cx);
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.stops = true;
        self.session
            .update(cx, |session, cx| session.cancel_build(cx));
        cx.notify();
    }

    pub(crate) fn prepare(&mut self, bluetooth: bool, window: &Window, cx: &mut Context<Self>) {
        let (handle, workbench) = (window.window_handle(), self.workbench.clone());
        let answer = move |this: &mut Self,
                           result: Result<Vec<String>, api::Failure>,
                           cx: &mut Context<Self>| {
            match result {
                Ok(_) => {
                    this.prepared = true;
                    this.look_for_ways(cx);
                }
                Err(failure) => this.problem = Some(failure.message),
            }
            cx.notify();
            // The file tree can have a new file.
            cx.defer(move |cx| {
                let done = handle.update(cx, |_, window, cx| {
                    workbench.update(cx, |this, cx| this.refresh(window, cx))
                });
                done.ok();
            });
        };
        self.problem = None;
        crate::debug::ask(&self.session.clone(), TakeUpdates { bluetooth }, answer, cx);
    }

    fn without_update(&self, page: Page, cx: &mut Context<Self>) -> Page {
        if self.prepared {
            let detail = "Then write the program to the device once with Upload. From the next \
                          version on, no probe is needed.";
            return self
                .own_key(page, cx)
                .status(Tone::Good, "The project is ready. Build it now", detail, cx)
                .button(pages::build_button());
        }
        let prepare = Button::new("take-updates")
            .primary()
            .label(match self.ways.uses_bluetooth {
                true => "Take updates over a cable",
                false => "Let it take updates",
            })
            .on_click(cx.listener(|this, _, window, cx| this.prepare(false, window, cx)));
        let over_bluetooth = self.ways.uses_bluetooth.then(|| self.bluetooth_button(cx));
        let explained = "Blinkwright adds MCUboot to sysbuild.conf, a small program that installs \
                         updates, and MCUmgr to prj.conf, which receives them. Other lines stay \
                         as they are.";
        page.status(
            Tone::Info,
            "This project makes no updates yet",
            "With two additions, its devices take new versions over a cable, without a debug \
             probe.",
            cx,
        )
        .body([div().text_sm().child(explained)])
        .body(over_bluetooth)
        .button(prepare)
    }

    fn bluetooth_button(&self, cx: &mut Context<Self>) -> Div {
        let button = Button::new("take-over-bluetooth")
            .outline()
            .label("Take updates over Bluetooth")
            .on_click(cx.listener(|this, _, window, cx| this.prepare(true, window, cx)));
        h_flex()
            .flex_none()
            .gap_3()
            .child(button)
            .child(muted("Its program uses Bluetooth already", cx))
    }

    /// Over a cable, somebody must hold the device in the hand.
    fn own_key(&self, page: Page, cx: &mut Context<Self>) -> Page {
        let text = "If you have no key of your own, make one under Project → Programs of the \
                    Build. The one that comes with the bootloader is public.";
        let title = "Anybody near the device can send it a program with the right key";
        match self.ways.over_bluetooth {
            true => page.body([note(Tone::Warning, title, text, cx)]),
            false => page,
        }
    }

    fn running(&self, page: Page, cx: &mut Context<Self>) -> Page {
        let progress = self.session.read(cx).updating();
        let (headline, detail) = progress.map_or(("Asking the device", ""), words);
        let sent = progress.filter(|now| now.step == UpdateStep::Sending);
        let bar = sent.map(|now| {
            h_flex()
                .flex_none()
                .gap_3()
                .child(Progress::new("update-progress").value(f32::from(now.percent)))
                .child(div().text_sm().child(format!("{} %", now.percent)))
        });
        let page = match self.stops {
            true => page.status(Tone::Busy, "Stopping", "", cx),
            false => page.status(Tone::Busy, headline, detail, cx),
        };
        // After the restart was ordered, the device goes on by itself.
        let can_stop = progress
            .is_none_or(|now| matches!(now.step, UpdateStep::Comparing | UpdateStep::Sending));
        let stop = Button::new("stop-update")
            .icon(IconName::Square)
            .label("Stop")
            .on_click(cx.listener(|this, _, _, cx| this.stop(cx)));
        let page = page.body(bar);
        match can_stop && !self.stops {
            true => page.button(stop),
            false => page,
        }
    }

    fn finished(&self, page: Page, done: &DeviceUpdate, cx: &mut Context<Self>) -> Page {
        let version = &done.version;
        if !done.kept {
            let keep = Button::new("keep-program")
                .primary()
                .label("Keep the new program")
                .on_click(cx.listener(|this, _, _, cx| this.keep(cx)));
            let headline = format!("Version {version} runs on trial");
            let detail = "Look whether it works. After the next restart, the old program is back.";
            return page
                .status(Tone::Warning, headline, detail, cx)
                .button(keep);
        }
        match done.was_there {
            true => page.status(
                Tone::Good,
                format!("The device already has version {version}"),
                "It runs this very program, so nothing was sent.",
                cx,
            ),
            false => page.status(
                Tone::Good,
                format!("Version {version} runs on the device"),
                format!("The device said so itself. It took {:.0} s.", done.seconds),
                cx,
            ),
        }
    }

    fn ready(&self, page: Page, image: &ProgramImage, cx: &mut Context<Self>) -> Page {
        let ports = self.devices();
        if ports.is_empty() {
            let look = Button::new("look-for-ports")
                .primary()
                .label("Look again")
                .on_click(cx.listener(|this, _, _, cx| this.look_for_ports(cx)));
            let detail = "Connect the device with its USB cable, or with a converter for its \
                          serial port. Some cables only charge.";
            return page
                .status(Tone::Info, "No device is connected", detail, cx)
                .body([self.around(cx)])
                .button(look);
        }
        let version = match image.version.as_str() {
            "" => "The update is ready".to_owned(),
            version => format!("Version {version} is ready to send"),
        };
        let detail = "No debug probe is needed. The device must already run a program that takes \
                      updates, such as an older version of this one.";
        let send = Button::new("send-update")
            .primary()
            .label(match self.problem.is_some() {
                true => "Try again",
                false => "Send the update",
            })
            .on_click(cx.listener(|this, _, _, cx| this.send(cx)));
        page.status(Tone::Info, version, detail, cx)
            .body([self.choice(ports, cx).child(self.around(cx))])
            .body(shows_details(cx).then(|| self.details(image, cx)))
            .details(cx)
            .button(send)
    }

    /// Looks for devices without a cable.
    fn around(&self, cx: &mut Context<Self>) -> Div {
        let hint = match &self.nearby {
            _ if self.looks_around => "Looking for a few seconds",
            Some(devices) if devices.is_empty() => {
                "None is near. Look whether it has power, and is not connected with a phone."
            }
            None if !self.ways.over_bluetooth => "For a program that takes updates over Bluetooth",
            _ => "",
        };
        let button = Button::new("look-around")
            .outline()
            .label("Look over Bluetooth")
            .disabled(self.looks_around)
            .on_click(cx.listener(|this, _, _, cx| this.look_around(cx)));
        h_flex()
            .flex_none()
            .gap_3()
            .child(button)
            .child(match self.looks_around {
                true => busy(hint, cx),
                false => muted(hint, cx),
            })
    }

    fn choice(&self, all: Vec<PortEntry>, cx: &Context<Self>) -> Div {
        let (view, chosen) = (cx.entity(), self.port.clone());
        let name = all.iter().find(|port| port.id == chosen);
        let label = name.map_or("That of the project".to_owned(), |port| port.name.clone());
        let menu = Button::new("update-port")
            .outline()
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                all.iter().cloned().fold(menu, |menu, port| {
                    let (view, is_chosen) = (view.clone(), port.id == chosen);
                    let item = PopupMenuItem::new(port.name).checked(is_chosen);
                    menu.item(item.on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| {
                            this.port.clone_from(&port.id);
                            cx.notify();
                        });
                    }))
                })
            });
        h_flex()
            .flex_none()
            .gap_3()
            .child(muted("Device", cx))
            .child(menu)
    }

    fn details(&self, image: &ProgramImage, cx: &Context<Self>) -> Div {
        let trial = Checkbox::new("on-trial")
            .small()
            .label("Only try it: the old program is back after the next restart")
            .checked(self.on_trial)
            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                this.on_trial = *checked;
                cx.notify();
            }));
        let size = image.size.map(bytes).unwrap_or_default();
        let lines = [
            ("File", image.update.as_deref().unwrap_or_default()),
            ("Board", &image.board),
            ("Size", &size),
            ("Port", &self.port),
        ];
        v_flex()
            .flex_none()
            .gap_3()
            .child(trial)
            .child(facts(lines, cx))
    }
}

impl Render for DeviceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = Page::new("Update a device");
        if self.runs {
            return self.running(page, cx).show(cx);
        }
        let page = page.problem(self.problem.clone());
        if let Some(done) = self.done.clone() {
            return self.finished(page, &done, cx).show(cx);
        }
        let (Some(update), Some(_)) = (self.update.clone(), &self.ports) else {
            let is_reading = self.problem.is_none();
            return match is_reading {
                true => page.busy("Looking for the device"),
                false => page,
            }
            .show(cx);
        };
        match update {
            None => self.without_update(page, cx).show(cx),
            Some(image) => self.ready(page, &image, cx).show(cx),
        }
    }
}

/// Devices that only exist in a test, the first of which takes updates.
#[cfg(any(test, feature = "measure"))]
pub(crate) fn near(port: &str) -> Vec<BluetoothDevice> {
    let device = |port: &str, name: &str, takes_updates| BluetoothDevice {
        port: port.into(),
        name: name.into(),
        strength: Some(-40),
        takes_updates,
    };
    vec![
        device(port, "Heart rate sensor", true),
        device("bluetooth:lamp", "Lamp", false),
    ]
}

#[cfg(any(test, feature = "measure"))]
impl DeviceView {
    #[cfg(test)]
    pub(crate) fn port(&self) -> &str {
        &self.port
    }

    #[cfg(test)]
    pub(crate) fn is_ready(&self) -> bool {
        self.update.is_some() && self.ports.is_some()
    }

    /// Ports that only exist in a test.
    pub(crate) fn use_port(&mut self, port: &str, cx: &mut Context<Self>) {
        self.port = port.into();
        self.ports = Some(vec![PortEntry {
            id: port.into(),
            name: "Emulated device".into(),
        }]);
        cx.notify();
    }

    pub(crate) fn has_ended(&self) -> bool {
        !self.runs && (self.done.is_some() || self.problem.is_some())
    }
}
