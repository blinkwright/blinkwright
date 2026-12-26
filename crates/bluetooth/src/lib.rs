//! Bluetooth Low Energy: which devices are near, and a connection with one that
//! exchanges bytes over one characteristic. Everything waits until it is done,
//! as the serial ports do.

mod link;
mod permission;

use std::{io, thread, time::Duration};

use btleplug::{
    api::{Central as _, CentralState, Manager as _, Peripheral as _, ScanFilter},
    platform::{Adapter, Manager, Peripheral},
};
use tokio::runtime::{Builder, Runtime};

pub use link::Link;
pub use permission::{CHECK, serve_check};
pub use uuid::{Uuid, uuid};

/// Before the name or the number of a device, where a port could also stand.
pub const PREFIX: &str = "bluetooth:";

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    /// What [`Link::open`] wants. On a Mac, each computer has its own numbers.
    pub id: String,
    /// Empty if it does not tell one.
    pub name: String,
    /// In dBm. Nearer to zero is nearer.
    pub strength: Option<i16>,
    /// It says that it has the service that was looked for. Without that, it
    /// may still have it.
    pub offers: bool,
}

/// Where to look, and what runs meanwhile.
struct Radio {
    runtime: Runtime,
    adapter: Adapter,
}

impl Radio {
    fn open() -> io::Result<Self> {
        permission::check()?;
        // The notifications arrive in a thread of their own.
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()?;
        let adapter = runtime.block_on(async {
            let manager = Manager::new().await.map_err(told)?;
            let adapters = manager.adapters().await.map_err(told)?;
            let missing = || io::Error::other("this computer has no Bluetooth, or it is off");
            adapters.into_iter().next().ok_or_else(missing)
        })?;
        let radio = Self { runtime, adapter };
        radio.wait_until_on()?;
        Ok(radio)
    }

    /// macOS needs a moment before it tells.
    fn wait_until_on(&self) -> io::Result<()> {
        for _ in 0..30 {
            match self.runtime.block_on(self.adapter.adapter_state()) {
                Ok(CentralState::PoweredOn) => return Ok(()),
                Ok(CentralState::PoweredOff) => {
                    return Err(io::Error::other(
                        "Bluetooth is off. Switch it on in the settings of the system",
                    ));
                }
                Ok(CentralState::Unknown) => thread::sleep(Duration::from_millis(100)),
                Err(error) => return Err(told(error)),
            }
        }
        Err(io::Error::other(
            "Bluetooth does not answer. Look whether it is on, and allowed for this program",
        ))
    }

    fn seen(&self, service: Uuid) -> io::Result<Vec<(Device, Peripheral)>> {
        self.runtime.block_on(async {
            let mut all = Vec::new();
            for one in self.adapter.peripherals().await.map_err(told)? {
                // A device can be gone again.
                let Ok(Some(told)) = one.properties().await else {
                    continue;
                };
                // Linux also lists those from earlier, without a strength.
                if told.rssi.is_none() {
                    continue;
                }
                let name = told.local_name.or(told.advertisement_name);
                let address = told.address.to_string();
                let name = name.filter(|name| !is_address(name, &address));
                let device = Device {
                    id: one.id().to_string(),
                    name: name.unwrap_or_default().trim().to_owned(),
                    strength: told.rssi,
                    offers: told.services.contains(&service),
                };
                all.push((device, one));
            }
            Ok(all)
        })
    }

    /// Looks around until `found` has what it wants, or the time is over.
    fn look<T>(
        &self,
        service: Uuid,
        time: Duration,
        mut found: impl FnMut(&[(Device, Peripheral)], Duration) -> Option<T>,
    ) -> io::Result<Option<T>> {
        // Those that are named by an earlier search may be gone.
        let begin = async {
            self.adapter.clear_peripherals().await?;
            // Without a filter: many devices do not tell all their services.
            self.adapter.start_scan(ScanFilter::default()).await
        };
        self.runtime.block_on(begin).map_err(told)?;
        let begun = std::time::Instant::now();
        let result = loop {
            thread::sleep(Duration::from_millis(100));
            let seen = match self.seen(service) {
                Ok(seen) => seen,
                Err(error) => break Err(error),
            };
            let since = begun.elapsed();
            let answer = found(&seen, since);
            if answer.is_some() || since >= time {
                break Ok(answer);
            }
        };
        self.runtime.block_on(self.adapter.stop_scan()).ok();
        result
    }
}

/// Linux writes the address of a device without a name where the name belongs.
fn is_address(name: &str, address: &str) -> bool {
    name.replace('-', ":").eq_ignore_ascii_case(address)
}

/// The devices around that have a name or offer this service. Those that offer
/// it come first, then the nearest.
pub fn devices(service: Uuid, time: Duration) -> io::Result<Vec<Device>> {
    let radio = Radio::open()?;
    let mut all = Vec::new();
    radio.look(service, time, |seen, _| {
        all = seen.iter().map(|(device, _)| device.clone()).collect();
        None::<()>
    })?;
    Ok(sorted(all))
}

fn sorted(mut all: Vec<Device>) -> Vec<Device> {
    all.retain(|device| device.offers || !device.name.is_empty());
    all.sort_by_key(|device| {
        let strength = device.strength.unwrap_or(i16::MIN);
        (!device.offers, std::cmp::Reverse(strength))
    });
    all
}

/// The one that is meant with a number or a name. An error if two have it.
fn named<'a>(all: &'a [Device], wanted: &str) -> Result<Option<&'a Device>, String> {
    let same = |device: &&Device| device.id.eq_ignore_ascii_case(wanted);
    if let Some(device) = all.iter().find(same) {
        return Ok(Some(device));
    }
    let mut named = all.iter().filter(|device| device.name == wanted);
    let first = named.next();
    match named.next() {
        Some(_) => Err(format!(
            "several devices have the name {wanted}. Name one by its number, as the list of \
             devices shows it"
        )),
        None => Ok(first),
    }
}

/// What Linux says if a connection ended as soon as it began.
const ENDED_AT_ONCE: &str = "le-connection-abort-by-local";
/// How Windows refuses a device that wants to be paired first, or encryption.
/// Its text is in the language of the system.
const NOT_PAIRED: [&str; 2] = ["0x80650005", "0x8065000F"];

fn told(error: btleplug::Error) -> io::Error {
    let text = error.to_string();
    if NOT_PAIRED.iter().any(|code| text.contains(code)) {
        return io::Error::new(
            io::ErrorKind::PermissionDenied,
            "it answers only after pairing. Pair it in the Bluetooth settings of the system, and \
             try again",
        );
    }
    let kind = match error {
        btleplug::Error::NotConnected => io::ErrorKind::NotConnected,
        _ if text.contains(ENDED_AT_ONCE) => io::ErrorKind::NotConnected,
        btleplug::Error::PermissionDenied => return permission::denied(),
        btleplug::Error::TimedOut(_) => io::ErrorKind::TimedOut,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, format!("Bluetooth: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str, strength: i16, offers: bool) -> Device {
        Device {
            id: id.into(),
            name: name.into(),
            strength: Some(strength),
            offers,
        }
    }

    #[test]
    fn linux_tells_a_lost_connection_in_words() {
        let kind = |text: &str| told(btleplug::Error::Other(text.into())).kind();
        assert_eq!(kind(ENDED_AT_ONCE), io::ErrorKind::NotConnected);
        assert_eq!(kind("something else"), io::ErrorKind::Other);
    }

    #[test]
    fn a_device_that_wants_pairing_says_so() {
        let text = r#"Error { code: HRESULT(0x80650005), message: "In any language." }"#;
        let error = told(btleplug::Error::Other(text.into()));
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(error.to_string().contains("Pair it"), "{error}");
    }

    #[test]
    fn an_address_is_no_name() {
        assert!(is_address("02-FB-3B-00-00-6F", "02:FB:3B:00:00:6F"));
        assert!(!is_address("Lamp-6F", "02:FB:3B:00:00:6F"));
    }

    #[test]
    fn those_that_can_be_used_come_first() {
        let all = sorted(vec![
            device("1", "Headphones", -40, false),
            device("2", "", -30, false),
            device("3", "Far", -80, true),
            device("4", "", -50, true),
        ]);
        let order: Vec<_> = all.iter().map(|device| device.id.as_str()).collect();
        assert_eq!(order, ["4", "3", "1"]);
    }

    #[test]
    fn a_name_must_be_clear() {
        let all = [
            device("AA", "Zephyr", -40, true),
            device("BB", "Zephyr", -50, true),
            device("CC", "Lamp", -60, false),
        ];
        assert!(named(&all, "Zephyr").unwrap_err().contains("several"));
        assert_eq!(named(&all, "bb"), Ok(Some(&all[1])));
        assert_eq!(named(&all, "Lamp"), Ok(Some(&all[2])));
        assert_eq!(named(&all, "lamp"), Ok(None));
    }
}
