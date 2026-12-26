//! First-run selection. Installing hooks happens only after the dialog closes.
use crate::{agent::Agent, hooks};

pub const AUTO_LABEL: &str = "Automatically connect newly detected agents";

struct Row {
    label: String,
    enabled: bool,
    checked: bool,
}

#[derive(Default)]
pub struct Selection {
    pub agents: Vec<Agent>,
    pub auto_connect: bool,
}

pub fn choose(detected: &[Agent]) -> Result<Selection, String> {
    let [claude, codex, gemini] = hooks::INTEGRATIONS.each_ref().map(|i| {
        let enabled = detected.contains(&i.agent);
        let label = if enabled {
            i.label()
        } else {
            format!("{} (not detected)", i.label())
        };
        Row {
            label,
            enabled,
            checked: enabled,
        }
    });
    let auto = Row {
        label: AUTO_LABEL.into(),
        enabled: true,
        checked: false,
    };
    let checked = dialog(&[claude, codex, gemini, auto])?;
    Ok(selection(detected, checked))
}

fn selection(detected: &[Agent], checked: [bool; 4]) -> Selection {
    let agents = hooks::INTEGRATIONS
        .iter()
        .zip(checked)
        .filter(|(i, on)| *on && detected.contains(&i.agent))
        .map(|(i, _)| i.agent)
        .collect();
    Selection {
        agents,
        auto_connect: checked[3],
    }
}

#[cfg(windows)]
fn dialog(rows: &[Row; 4]) -> Result<[bool; 4], String> {
    use windows::core::{w, HSTRING};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        DialogBoxParamW, EndDialog, GetDlgItem, SendDlgItemMessageW, SetDlgItemTextW, BM_GETCHECK,
        BM_SETCHECK, WM_CLOSE, WM_COMMAND, WM_INITDIALOG,
    };

    // Control IDs in assets/setup.rc. The return value is a bit per checkbox.
    const IDS: [i32; 4] = [101, 102, 103, 104];
    unsafe extern "system" fn handle(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
        match msg {
            WM_INITDIALOG => {
                // DialogBoxParamW is synchronous. Only initialization borrows rows.
                let rows = &*(l.0 as *const [Row; 4]);
                for (id, row) in IDS.into_iter().zip(rows) {
                    let _ = SetDlgItemTextW(hwnd, id, &HSTRING::from(&row.label));
                    if let Ok(control) = GetDlgItem(Some(hwnd), id) {
                        let _ = EnableWindow(control, row.enabled);
                    }
                    SendDlgItemMessageW(
                        hwnd,
                        id,
                        BM_SETCHECK,
                        WPARAM(row.checked as usize),
                        LPARAM(0),
                    );
                }
                1
            }
            WM_CLOSE => {
                let _ = EndDialog(hwnd, 0);
                1
            }
            WM_COMMAND => {
                let result = match w.0 & 0xffff {
                    1 => {
                        let mut mask = 0;
                        for (bit, id) in IDS.into_iter().enumerate() {
                            if SendDlgItemMessageW(hwnd, id, BM_GETCHECK, WPARAM(0), LPARAM(0)).0
                                == 1
                            {
                                mask |= 1 << bit;
                            }
                        }
                        mask
                    }
                    2 => 0, // Skip or Escape.
                    _ => return 0,
                };
                let _ = EndDialog(hwnd, result);
                1
            }
            _ => 0,
        }
    }

    let mask = unsafe {
        let module = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        DialogBoxParamW(
            Some(module.into()),
            w!("SUAVEZ_SETUP"),
            None,
            Some(handle),
            LPARAM(rows as *const _ as isize),
        )
    };
    if mask == -1 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(std::array::from_fn(|bit| mask & (1 << bit) != 0))
}

#[cfg(target_os = "macos")]
fn dialog(rows: &[Row; 4]) -> Result<[bool; 4], String> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSApplication, NSButton, NSView};
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

    let mtm = MainThreadMarker::new().ok_or("Setup must run on the main thread")?;
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str("Connect your coding agents"));
    alert.setInformativeText(&NSString::from_str(
        "Sua Vez adds hooks to the agents you select. You can change these later in Settings → Integrations.",
    ));
    let view = NSView::new(mtm);
    let frame = |y, height| NSRect::new(NSPoint::new(0.0, y), NSSize::new(340.0, height));
    view.setFrame(frame(0.0, 110.0));
    let mut buttons = Vec::new();
    for (row, y) in rows.iter().zip([86.0, 61.0, 36.0, 0.0]) {
        // No target or selector. Read each checkbox after the modal returns.
        let button = unsafe {
            NSButton::checkboxWithTitle_target_action(
                &NSString::from_str(&row.label),
                None,
                None,
                mtm,
            )
        };
        button.setFrame(frame(y, 24.0));
        button.setEnabled(row.enabled);
        button.setState(row.checked as isize);
        view.addSubview(&button);
        buttons.push(button);
    }
    alert.setAccessoryView(Some(&view));
    let _ = alert.addButtonWithTitle(&NSString::from_str("Connect selected"));
    let skip = alert.addButtonWithTitle(&NSString::from_str("Skip"));
    skip.setKeyEquivalent(&NSString::from_str("\u{1b}"));
    let app = NSApplication::sharedApplication(mtm);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
    let accepted = alert.runModal() == NSAlertFirstButtonReturn;
    app.deactivate();
    Ok(std::array::from_fn(|i| accepted && buttons[i].state() == 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_only_checked_and_detected_agents() {
        let detected = [Agent::Claude, Agent::Codex];
        let choice = selection(&detected, [false, true, true, true]);
        assert_eq!(choice.agents, [Agent::Codex]);
        assert!(choice.auto_connect);
        let skipped = selection(&detected, [false; 4]);
        assert!(skipped.agents.is_empty());
        assert!(!skipped.auto_connect);
    }

    #[cfg(windows)]
    #[test]
    fn setup_dialog_is_embedded() {
        use windows::core::w;
        use windows::Win32::System::LibraryLoader::FindResourceW;
        use windows::Win32::UI::WindowsAndMessaging::RT_DIALOG;

        let resource = unsafe { FindResourceW(None, w!("SUAVEZ_SETUP"), RT_DIALOG) };
        assert!(!resource.is_invalid());
    }
}
