//! Keeps the mouse and the touchpad from waking the laptop: they are switched off while the screen is off. With Modern
//! Standby they wake it even without the permission that `powercfg /devicedisablewake` takes away (tried 2026-12-17).
//! Windows switches them on again by itself when it restarts.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::core::{HSTRING, w};

const RETRY: Duration = Duration::from_secs(2);

enum Message {
    Off,
    On,
    Quit(Sender<()>),
}

/// Works on its own thread: Windows may need a second for a device.
pub struct Pointers(Sender<Message>);

impl Pointers {
    /// Switches on what a crash has left off. `note` gets a line about every change.
    pub fn start(note: impl Fn(String) + Send + 'static) -> Self {
        let (tx, rx) = channel();
        std::thread::spawn(move || run(&rx, &note));
        Self(tx)
    }

    pub fn off(&self) {
        let _ = self.0.send(Message::Off);
    }

    pub fn on(&self) {
        let _ = self.0.send(Message::On);
    }

    /// Switches everything on and waits for it.
    pub fn quit(&self) {
        let (tx, rx) = channel();
        let _ = self.0.send(Message::Quit(tx));
        let _ = rx.recv_timeout(Duration::from_secs(5));
    }
}

fn run(rx: &Receiver<Message>, note: &impl Fn(String)) {
    let file = std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("OmenTray").join("pointers-off.txt"));
    // The devices that are off, also in a file, for the case of a crash
    let mut off: Vec<String> = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok())
        .map_or(Vec::new(), |t| t.lines().map(String::from).collect());
    let save = |off: &[String]| {
        let Some(file) = &file else { return false };
        if off.is_empty() { std::fs::remove_file(file).is_ok() } else { std::fs::write(file, off.join("\n")).is_ok() }
    };
    let mut message = Message::On;
    loop {
        match &message {
            Message::Off => {
                let found = find();
                let mut all = off.clone();
                all.extend(found.iter().filter(|id| !off.contains(id)).cloned());
                if !all.is_empty() && save(&all) {
                    off = all;
                    for id in &found {
                        note(format!("{id} off: {}", switch(id, false)));
                    }
                }
            }
            Message::On | Message::Quit(_) if !off.is_empty() => {
                off.retain(|id| {
                    let result = switch(id, true);
                    note(format!("{id} on: {result}"));
                    !matches!(result, "done" | "not connected")
                });
                save(&off);
            }
            _ => {}
        }
        if let Message::Quit(done) = message {
            let _ = done.send(());
            return;
        }
        let retry = matches!(message, Message::On) && !off.is_empty();
        let next = if retry { rx.recv_timeout(RETRY) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
        message = match next {
            Ok(m) => rx.try_iter().fold(m, |old, new| if matches!(old, Message::Quit(_)) { old } else { new }),
            Err(RecvTimeoutError::Timeout) => Message::On,
            Err(RecvTimeoutError::Disconnected) => return,
        };
    }
}

fn locate(id: &str) -> Option<u32> {
    let mut device = 0;
    let code = unsafe { CM_Locate_DevNodeW(&mut device, &HSTRING::from(id), CM_LOCATE_DEVNODE_NORMAL) };
    (code == CR_SUCCESS).then_some(device)
}

fn switch(id: &str, on: bool) -> &'static str {
    let Some(device) = locate(id) else { return "not connected" };
    // Without CM_DISABLE_PERSIST, so only until Windows restarts
    let code = unsafe { if on { CM_Enable_DevNode(device, 0) } else { CM_Disable_DevNode(device, CM_DISABLE_UI_NOT_OK) } };
    match code {
        CR_SUCCESS => "done",
        CR_ACCESS_DENIED => "access denied",
        CR_REMOVE_VETOED => "refused",
        CR_NOT_DISABLEABLE => "cannot be switched off",
        _ => "failed",
    }
}

/// The mice and touchpads that work now.
fn find() -> Vec<String> {
    let class = w!("{4d36e96f-e325-11ce-bfc1-08002be10318}"); // mice and other pointing devices
    let flags = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
    let mut size = 0;
    if unsafe { CM_Get_Device_ID_List_SizeW(&mut size, class, flags) } != CR_SUCCESS {
        return Vec::new();
    }
    let mut list = vec![0u16; size as usize];
    if unsafe { CM_Get_Device_ID_ListW(class, &mut list, flags) } != CR_SUCCESS {
        return Vec::new();
    }
    let mut found = Vec::new();
    for id in list.split(|c| *c == 0).filter(|id| !id.is_empty()).map(String::from_utf16_lossy) {
        if !locate(&id).is_some_and(works) {
            continue; // the user may have switched it off: leave it so
        }
        // A touchpad is more than its mouse part: Windows reads the fingers from another one. So the whole of it
        let id = parent(&id).filter(|p| p.to_uppercase().starts_with(r"ACPI\")).unwrap_or(id);
        if !found.contains(&id) {
            found.push(id);
        }
    }
    found
}

fn works(device: u32) -> bool {
    let (mut status, mut problem) = (CM_DEVNODE_STATUS_FLAGS::default(), CM_PROB::default());
    let code = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, device, 0) };
    code == CR_SUCCESS && status.0 & DN_STARTED.0 != 0
}

fn parent(id: &str) -> Option<String> {
    let mut device = 0;
    let mut text = [0u16; 256];
    unsafe {
        if CM_Get_Parent(&mut device, locate(id)?, 0) != CR_SUCCESS || CM_Get_Device_IDW(device, &mut text, 0) != CR_SUCCESS {
            return None;
        }
    }
    let length = text.iter().position(|c| *c == 0)?;
    Some(String::from_utf16_lossy(&text[..length]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs this laptop: run with `cargo test --lib -- --ignored --nocapture pointers`. As administrator it switches
    /// the mouse and the touchpad off for 4 seconds.
    #[test]
    #[ignore]
    fn pointers_on_this_laptop() {
        let found = find();
        println!("{found:#?}");
        assert!(!found.is_empty());
        let start = std::time::Instant::now();
        let pointers = Pointers::start(move |text| println!("{:.2} s {text}", start.elapsed().as_secs_f32()));
        pointers.off();
        std::thread::sleep(Duration::from_secs(4));
        println!("working while off: {:?}", find());
        pointers.quit();
        std::thread::sleep(Duration::from_secs(2));
        println!("working after: {:?}", find());
        assert_eq!(find(), found);
    }
}
