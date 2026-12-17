//! The Omen key: HP's firmware reports it as a WMI event. Nothing is registered permanently.

use crate::bios::{Result, allow_calls, connect, err};
use std::time::{Duration, Instant};
use windows::Win32::System::Wmi::*;
use windows::core::BSTR;

const KEY_EVENT: &str = "SELECT * FROM hpqBEvnt WHERE eventData = 8613 AND eventId = 29";
/// Ignore repeats of one press.
const REPEAT: Duration = Duration::from_millis(400);

/// Calls `pressed` on its own thread for every press, reconnecting if WMI goes away.
pub fn watch(pressed: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        let mut last: Option<Instant> = None;
        loop {
            let _ = listen("root\\wmi", KEY_EVENT, || {
                let now = Instant::now();
                if last.is_none_or(|t| now.duration_since(t) >= REPEAT) {
                    pressed();
                }
                last = Some(now);
                true
            });
            std::thread::sleep(Duration::from_secs(10));
        }
    });
}

/// Runs `on_event` for every event until it returns false.
fn listen(namespace: &str, query: &str, mut on_event: impl FnMut() -> bool) -> Result<()> {
    let services = connect(namespace)?;
    let events = unsafe {
        services.ExecNotificationQuery(
            &BSTR::from("WQL"), &BSTR::from(query), WBEM_FLAG_RETURN_IMMEDIATELY | WBEM_FLAG_FORWARD_ONLY, None,
        )
    }
    .map_err(err("ExecNotificationQuery"))?;
    allow_calls(&events)?;
    loop {
        let mut event = [None];
        let mut count = 0;
        unsafe { events.Next(WBEM_INFINITE, &mut event, &mut count) }.ok().map_err(err("Next"))?;
        if count > 0 && !on_event() {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The clock stands in for the key, which needs administrator rights and a finger.
    #[test]
    fn receives_wmi_events() {
        let mut seen = 0;
        let clock = "SELECT * FROM __InstanceModificationEvent WITHIN 1 WHERE TargetInstance ISA 'Win32_LocalTime'";
        listen("root\\cimv2", clock, || {
            seen += 1;
            seen < 2
        })
        .unwrap();
        assert_eq!(seen, 2);
    }
}
