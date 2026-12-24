#![windows_subsystem = "windows"]

use omentray::board;
use omentray::control::{Mode, Status};
use omentray::icon;
use omentray::key;
use omentray::link::{FromWindow, ToWindow};
use omentray::load_test;
use omentray::plan::HERTZ;
use omentray::pointers::Pointers;
use omentray::recycle_bin;
use omentray::settings::Middle;
use omentray::wheel;
use omentray::worker::{Command, Worker};
use std::cell::{Cell, RefCell};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::PtInRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const WM_TRAY: u32 = WM_APP + 1;
const WM_STATUS: u32 = WM_APP + 2;
const WM_WINDOW_CLOSED: u32 = WM_APP + 3;
const WM_OMEN_KEY: u32 = WM_APP + 4;
const ID_MODE: usize = 100; // + index in Mode::ALL
const ID_BOOST: usize = 200;
const ID_STEALTH: usize = 250;
const ID_QUIT: usize = 300;
const ID_WINDOW: usize = 400;
const ID_LOG: usize = 500;
const ID_HERTZ: usize = 600; // + index in HERTZ
const ID_BRIGHTNESS: usize = 700; // + percent
const ID_BIN_OPEN: usize = 900;
const ID_BIN_EMPTY: usize = 901;
/// Percent for one notch of the wheel.
const WHEEL_STEP: i32 = 5;

thread_local! {
    static WORKER: RefCell<Option<Worker>> = const { RefCell::new(None) };
    static POINTERS: RefCell<Option<Pointers>> = const { RefCell::new(None) };
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
    /// The icon in the tray, and the mode, GPU boost and Stealth that it was drawn for.
    static ICON: Cell<Option<(HICON, Mode, bool, bool)>> = const { Cell::new(None) };
    /// While the pointer is over the icon: where that is, and the part of a notch not used yet.
    static WHEEL: Cell<Option<(RECT, i32)>> = const { Cell::new(None) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

/// The fan curves window, a child process that closes when its stdin does.
struct Window {
    process: Child,
    input: ChildStdin,
}

impl Window {
    fn send(&mut self, message: &ToWindow) -> bool {
        writeln!(self.input, "{}", message.encode()).is_ok()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Err(e) = board::check() {
        show_error(&e);
        return;
    }
    // Read-only sensor log, one line per second: omentray --log result.csv 60
    // The same with every CPU core busy, after 10 s of rest: omentray --load result.csv 240
    if args.len() == 4 && matches!(args[1].as_str(), "--log" | "--load") {
        let load = args[1] == "--load";
        let result = load_test::run(&args[2], args[3].parse().unwrap_or(10), load);
        if let Err(e) = &result {
            let _ = std::fs::write(&args[2], format!("error: {e}\n"));
        }
        if load {
            let text = result.map_or_else(|e| e, |_| format!("The test is finished:\n{}", args[2]));
            unsafe { MessageBoxW(None, &HSTRING::from(text), w!("OmenTray"), MB_OK) };
        }
        return;
    }
    let result = if args.get(1).is_some_and(|a| a == "--window") {
        omentray::window::run()
    } else {
        run().map_err(|e| e.to_string())
    };
    if let Err(e) = result {
        show_error(&e);
    }
}

fn show_error(text: &str) {
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("OmenTray"), MB_ICONERROR) };
}

fn run() -> windows::core::Result<()> {
    unsafe {
        let _mutex = CreateMutexW(None, true, w!("Local\\OmenTray"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: w!("OmenTray"),
            ..Default::default()
        };
        RegisterClassW(&class);
        // A normal hidden window: message-only windows do not receive sleep and shutdown broadcasts
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0), w!("OmenTray"), w!("OmenTray"), WS_OVERLAPPED, 0, 0, 0, 0, None, None,
            Some(instance), None,
        )?;

        // Explorer restarts drop tray icons; let its message through to this elevated process
        let created = RegisterWindowMessageW(w!("TaskbarCreated"));
        TASKBAR_CREATED.set(created);
        let _ = ChangeWindowMessageFilterEx(hwnd, created, MSGFLT_ALLOW, None);

        let target = hwnd.0 as isize;
        let worker = Worker::start(move || {
            let _ = PostMessageW(Some(HWND(target as *mut _)), WM_STATUS, WPARAM(0), LPARAM(0));
        });
        let notes = worker.clone();
        POINTERS.set(Some(Pointers::start(move |text| notes.send(Command::Note(text)))));
        WORKER.set(Some(worker));
        // The message about sleep comes minutes after the screen goes dark, too late for the mouse
        let _ = RegisterPowerSettingNotification(hwnd.into(), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
        key::watch(move || {
            let _ = PostMessageW(Some(HWND(target as *mut _)), WM_OMEN_KEY, WPARAM(0), LPARAM(0));
        });
        update_tray(hwnd, NIM_ADD);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        Ok(())
    }
}

/// A clone, so no borrow is held while a nested message loop (menu) runs.
fn worker() -> Option<Worker> {
    WORKER.with_borrow(|w| w.clone())
}

fn screen_changed(on: bool) {
    let wanted = worker().is_some_and(|w| w.settings().options.pointers_off);
    POINTERS.with_borrow(|p| match p {
        Some(p) if on => p.on(),
        Some(p) if wanted => p.off(),
        _ => {}
    });
}

fn stop_worker() {
    if let Some(p) = POINTERS.take() {
        p.quit();
    }
    if let Some(w) = WORKER.take() {
        w.send_and_wait(Command::Quit, Duration::from_secs(10));
    }
}

fn open_window(hwnd: HWND) -> std::io::Result<()> {
    let already_open = WINDOW.with_borrow_mut(|w| {
        w.as_mut().is_some_and(|w| {
            let _ = unsafe { AllowSetForegroundWindow(w.process.id()) };
            w.send(&ToWindow::Focus)
        })
    });
    let Some(worker) = worker() else { return Ok(()) };
    if already_open {
        return Ok(());
    }
    let mut process = std::process::Command::new(std::env::current_exe()?)
        .arg("--window")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let (Some(input), Some(output)) = (process.stdin.take(), process.stdout.take()) else { return Ok(()) };
    let _ = unsafe { AllowSetForegroundWindow(process.id()) };
    let id = process.id() as usize;
    let mut window = Window { process, input };
    let settings = worker.settings();
    window.send(&ToWindow::Curves(settings.curves));
    window.send(&ToWindow::Plans(settings.plans));
    window.send(&ToWindow::Options(settings.options));
    window.send(&ToWindow::Status(worker.status()));
    for (at, power) in worker.power_history().samples {
        window.send(&ToWindow::Power { age: at.elapsed(), power });
    }
    WINDOW.set(Some(window));
    worker.send(Command::Watch(true));

    let target = hwnd.0 as isize;
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines() {
            let Ok(line) = line else { break };
            match FromWindow::decode(&line) {
                Some(FromWindow::Mode(mode)) => worker.send(Command::Mode(mode)),
                Some(FromWindow::Boost(on)) => worker.send(Command::Boost(on)),
                Some(FromWindow::Curves(curves)) => worker.send(Command::Curves(curves)),
                Some(FromWindow::Plan(online, plan)) => worker.send(Command::Plan(online, plan)),
                Some(FromWindow::Options(options)) => worker.send(Command::Options(options)),
                None => {}
            }
        }
        worker.send(Command::Watch(false));
        let _ = unsafe { PostMessageW(Some(HWND(target as *mut _)), WM_WINDOW_CLOSED, WPARAM(id), LPARAM(0)) };
    });
    Ok(())
}

/// The Omen key shows the window, brings it forward, or closes it if it is already in front.
fn toggle_window(hwnd: HWND) -> std::io::Result<()> {
    let mut front = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut front)) };
    let in_front = WINDOW.with_borrow(|w| w.as_ref().is_some_and(|w| w.process.id() == front));
    if in_front {
        WINDOW.take(); // closes its stdin, and with it the window
        return Ok(());
    }
    // Windows lets only the process with the latest input raise a window, and the key came through WMI:
    // release a key that does not exist to count as that process
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: KEYEVENTF_KEYUP, ..Default::default() },
        },
    };
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
    open_window(hwnd)
}

fn describe(s: &Status) -> String {
    if let Some(e) = &s.error {
        return format!("OmenTray: error\n{e}");
    }
    let note = match (s.guard, s.yielded) {
        (true, _) => " (hot: extra cooling)",
        (_, true) => " (firmware in control)",
        _ => "",
    };
    let cpu = s.cpu_temp.map_or("n/a".into(), |t| format!("{t}°C"));
    format!(
        "{}{note}\nFans {} / {} RPM\nCPU {cpu}, board {}°C\nGPU limit {} W",
        s.mode.name(), s.cpu as u32 * 100, s.gpu as u32 * 100, s.sensor, if s.boost { 140 } else { 80 }
    )
}

fn create_icon(status: &Status, stealth: bool) -> HICON {
    let pixels = icon::draw(status.mode, status.boost, stealth);
    let mask = [0u8; icon::SIZE * icon::SIZE / 8];
    let side = icon::SIZE as i32;
    unsafe { CreateIcon(None, side, side, 1, 32, mask.as_ptr(), pixels.as_ptr()) }.unwrap_or_default()
}

unsafe fn update_tray(hwnd: HWND, action: NOTIFY_ICON_MESSAGE) {
    let Some(worker) = worker() else { return };
    let status = worker.status();
    let old = ICON.get();
    let stealth = worker.settings().stealth.is_some();
    let drawn = old.filter(|(_, mode, boost, pale)| (*mode, *boost, *pale) == (status.mode, status.boost, stealth));
    unsafe {
        let new = drawn.map_or_else(|| create_icon(&status, stealth), |d| d.0);
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: new,
            ..Default::default()
        };
        let last = data.szTip.len() - 1;
        let mut tip = describe(&status);
        if stealth {
            tip = tip.replacen('\n', ", Stealth\n", 1);
        }
        if let Some(brightness) = worker.brightness() {
            tip += &format!("\nBrightness {brightness} %");
        }
        for (slot, unit) in data.szTip[..last].iter_mut().zip(tip.encode_utf16()) {
            *slot = unit;
        }
        let _ = Shell_NotifyIconW(action, &data);
        if drawn.is_none() {
            ICON.set((!new.is_invalid()).then_some((new, status.mode, status.boost, stealth)));
            if let Some((old, ..)) = old {
                let _ = DestroyIcon(old);
            }
        }
    }
}

fn pointer() -> POINT {
    let mut at = POINT::default();
    let _ = unsafe { GetCursorPos(&mut at) };
    at
}

/// The pointer has moved over the icon: listen to the wheel until it leaves.
fn start_wheel(hwnd: HWND) {
    if WHEEL.get().is_some() || !worker().is_some_and(|w| w.settings().options.wheel) {
        return;
    }
    let at = pointer();
    let icon = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: hwnd, uID: 1, ..Default::default()
    };
    let area = unsafe { Shell_NotifyIconGetRect(&icon) }
        .ok()
        .filter(|r| unsafe { PtInRect(r, at) }.as_bool())
        // The icon is somewhere else, for example in the list of hidden icons
        .unwrap_or(RECT { left: at.x - 12, top: at.y - 12, right: at.x + 12, bottom: at.y + 12 });
    if wheel::listen(hwnd, true) {
        WHEEL.set(Some((area, 0)));
    }
}

/// Mouse input while the pointer is, or was just now, over the icon.
fn use_wheel(hwnd: HWND, message: LPARAM) {
    let Some((area, rest)) = WHEEL.get() else { return };
    if !unsafe { PtInRect(&area, pointer()) }.as_bool() {
        WHEEL.set(None);
        wheel::listen(hwnd, false);
        return;
    }
    let turned = rest + wheel::turned(message);
    WHEEL.set(Some((area, turned % 120)));
    if let Some(worker) = worker().filter(|_| turned / 120 != 0) {
        worker.send(Command::BrightnessBy(turned / 120 * WHEEL_STEP));
    }
}

fn middle_click() {
    let Some(worker) = worker() else { return };
    worker.send(match worker.settings().options.middle {
        Middle::Nothing => return,
        Middle::Boost => Command::Boost(!worker.status().boost_wanted),
        Middle::Auto => Command::ToggleMode(Mode::Auto),
        Middle::Custom => Command::ToggleMode(Mode::Custom),
        Middle::NightLight => Command::NightLight,
        Middle::Stealth => Command::Stealth,
    });
}

unsafe fn show_menu(hwnd: HWND) -> windows::core::Result<()> {
    let Some(worker) = worker() else { return Ok(()) };
    let s = worker.status();
    let settings = worker.settings();
    let logging = settings.log;
    unsafe {
        let menu = CreatePopupMenu()?;
        let add = |flags: MENU_ITEM_FLAGS, id: usize, text: &str| {
            AppendMenuW(menu, MF_STRING | flags, id, &HSTRING::from(text))
        };
        let separator = || AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let checked = |on| if on { MF_CHECKED } else { MF_UNCHECKED };

        for line in describe(&s).lines().skip(1) {
            add(MF_GRAYED, 0, line)?;
        }
        separator()?;
        for (i, mode) in Mode::ALL.into_iter().enumerate() {
            let text = match mode.levels() {
                Some((c, g)) => format!("{}\t{} / {} RPM", mode.name(), c as u32 * 100, g as u32 * 100),
                None => mode.name().to_string(),
            };
            add(checked(s.mode == mode), ID_MODE + i, &text)?;
        }
        separator()?;
        let screen = CreatePopupMenu()?;
        let hertz = worker.power().and_then(|(_, p)| p.hertz);
        for (i, rate) in HERTZ.into_iter().enumerate() {
            AppendMenuW(screen, MF_STRING | checked(hertz == Some(rate)), ID_HERTZ + i, &HSTRING::from(format!("{rate} Hz")))?;
        }
        AppendMenuW(screen, MF_SEPARATOR, 0, PCWSTR::null())?;
        let brightness = worker.brightness().map(usize::from);
        for percent in (20..=100).step_by(20) {
            let text = HSTRING::from(format!("Brightness {percent} %"));
            AppendMenuW(screen, MF_STRING | checked(brightness == Some(percent)), ID_BRIGHTNESS + percent, &text)?;
        }
        AppendMenuW(menu, MF_POPUP, screen.0 as usize, w!("Screen"))?;
        add(MF_UNCHECKED, ID_WINDOW, "Fan curves...")?;
        let boost = if s.boost == s.boost_wanted { "GPU boost\t140 W" } else { "GPU boost (waiting)\t140 W" };
        add(checked(s.boost_wanted), ID_BOOST, boost)?;
        add(checked(settings.stealth.is_some()), ID_STEALTH, "Stealth\tquiet and dark")?;
        add(checked(logging), ID_LOG, "Write log")?;
        separator()?;
        let bin = CreatePopupMenu()?;
        let contents = recycle_bin::Contents::read();
        let about = contents.as_ref().map_or("Contents unknown".into(), |c| c.describe());
        AppendMenuW(bin, MF_STRING | MF_GRAYED, 0, &HSTRING::from(about))?;
        AppendMenuW(bin, MF_SEPARATOR, 0, PCWSTR::null())?;
        AppendMenuW(bin, MF_STRING, ID_BIN_OPEN, w!("Open"))?;
        let nothing = contents.is_some_and(|c| c.items == 0);
        AppendMenuW(bin, MF_STRING | if nothing { MF_GRAYED } else { MF_ENABLED }, ID_BIN_EMPTY, w!("Empty..."))?;
        AppendMenuW(menu, MF_POPUP, bin.0 as usize, w!("Recycle Bin"))?;
        separator()?;
        add(MF_UNCHECKED, ID_QUIT, "Exit")?;

        let at = pointer();
        let _ = SetForegroundWindow(hwnd); // otherwise the menu stays open after clicking elsewhere
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, hwnd, None).0 as usize;
        DestroyMenu(menu)?;
        match chosen {
            ID_BOOST => worker.send(Command::Boost(!s.boost_wanted)),
            ID_LOG => worker.send(Command::Log(!logging)),
            ID_STEALTH => worker.send(Command::Stealth),
            ID_QUIT => DestroyWindow(hwnd)?,
            ID_BIN_OPEN => {
                if let Err(e) = recycle_bin::open() {
                    show_error(&e.to_string());
                }
            }
            ID_BIN_EMPTY => recycle_bin::empty(),
            ID_WINDOW => {
                if let Err(e) = open_window(hwnd) {
                    show_error(&e.to_string());
                }
            }
            id if (ID_MODE..ID_MODE + Mode::ALL.len()).contains(&id) => {
                worker.send(Command::Mode(Mode::ALL[id - ID_MODE]))
            }
            id if (ID_HERTZ..ID_HERTZ + HERTZ.len()).contains(&id) => worker.send(Command::Hertz(HERTZ[id - ID_HERTZ])),
            id if (ID_BRIGHTNESS..=ID_BRIGHTNESS + 100).contains(&id) => {
                worker.send(Command::Brightness((id - ID_BRIGHTNESS) as u8))
            }
            _ => {}
        }
    }
    Ok(())
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TRAY => {
                match lp.0 as u32 {
                    WM_LBUTTONUP => {
                        if let Err(e) = open_window(hwnd) {
                            show_error(&e.to_string());
                        }
                    }
                    WM_MOUSEMOVE => start_wheel(hwnd),
                    WM_MBUTTONUP => middle_click(),
                    WM_RBUTTONUP => {
                        let _ = show_menu(hwnd);
                    }
                    _ => {}
                }
            }
            WM_INPUT => {
                use_wheel(hwnd, lp);
                return DefWindowProcW(hwnd, msg, wp, lp); // frees the message
            }
            WM_STATUS => {
                update_tray(hwnd, NIM_MODIFY);
                if let Some(worker) = worker() {
                    WINDOW.with_borrow_mut(|w| {
                        if let Some(w) = w {
                            w.send(&ToWindow::Status(worker.status()));
                            if let Some((at, power)) = worker.power() {
                                w.send(&ToWindow::Power { age: at.elapsed(), power });
                            }
                        }
                    });
                }
            }
            WM_OMEN_KEY => {
                if let Err(e) = toggle_window(hwnd) {
                    show_error(&e.to_string());
                }
            }
            WM_WINDOW_CLOSED => {
                let current = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.process.id() as usize));
                if current == Some(wp.0) {
                    WINDOW.take();
                } else if current.is_some()
                    && let Some(worker) = worker()
                {
                    worker.send(Command::Watch(true)); // another window was opened meanwhile
                }
            }
            WM_POWERBROADCAST => {
                if wp.0 as u32 == PBT_POWERSETTINGCHANGE && lp.0 != 0 {
                    let setting = &*(lp.0 as *const POWERBROADCAST_SETTING);
                    if setting.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                        screen_changed(setting.Data[0] != 0); // 0 off, 1 on, 2 dimmed
                    }
                }
                if let Some(w) = worker() {
                    match wp.0 as u32 {
                        PBT_APMSUSPEND => w.send_and_wait(Command::Suspend, Duration::from_millis(1500)),
                        PBT_APMPOWERSTATUSCHANGE => w.send(Command::PowerChanged),
                        PBT_APMRESUMEAUTOMATIC => w.send(Command::Resume),
                        PBT_APMRESUMESUSPEND => screen_changed(true), // the user is here
                        _ => {}
                    }
                }
                return LRESULT(1);
            }
            WM_ENDSESSION if wp.0 != 0 => stop_worker(),
            WM_DESTROY => {
                let data = NOTIFYICONDATAW {
                    cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: 1,
                    ..Default::default()
                };
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
                WINDOW.take(); // closes its stdin, and with it the window
                stop_worker();
                PostQuitMessage(0);
            }
            m if m != 0 && m == TASKBAR_CREATED.get() => update_tray(hwnd, NIM_ADD),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}
