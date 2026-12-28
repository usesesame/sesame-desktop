mod picker;

use crate::{host::HostCore, services::refused};
use serde::{Deserialize, Serialize};
use sesame_app::application::quick_access as quick;
use sesame_native_ui::{
    approval::Event,
    backend::{Failure, Stamp},
};
use std::{
    collections::HashMap,
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

pub use picker::run;

#[derive(Serialize, Deserialize)]
enum Request {
    Search(u64, String),
    Select(u64, usize, Option<usize>),
}
#[derive(Serialize, Deserialize)]
struct Row {
    kind: String,
    title: String,
    subtitle: String,
    actions: Vec<String>,
}
#[derive(Serialize, Deserialize)]
struct Screen {
    serial: u64,
    dark: bool,
    capture: bool,
    rows: Vec<Row>,
}

fn send<W: Write, T: Serialize>(writer: &mut W, message: &T) -> Result<(), ()> {
    let bytes = serde_json::to_vec(message).map_err(|_| ())?;
    if bytes.len() > 65536 {
        return Err(());
    }
    writer
        .write_all(&(bytes.len() as u32).to_le_bytes())
        .map_err(|_| ())?;
    writer
        .write_all(&bytes)
        .and_then(|_| writer.flush())
        .map_err(|_| ())
}
fn receive<T: serde::de::DeserializeOwned>(reader: &mut impl Read, max: u32) -> Result<T, ()> {
    let mut header = [0; 4];
    reader.read_exact(&mut header).map_err(|_| ())?;
    let size = u32::from_le_bytes(header);
    if size == 0 || size > max {
        return Err(());
    }
    let mut bytes = vec![0; size as usize];
    reader.read_exact(&mut bytes).map_err(|_| ())?;
    serde_json::from_slice(&bytes).map_err(|_| ())
}

type Keys = HashMap<Arc<str>, usize>;

fn same_session(core: &HostCore, epoch: u64, generation: u64) -> bool {
    core.state.session_epoch() == epoch
        && core.bridge.generation.load(Ordering::Acquire) == generation
}

fn picker_open(core: &HostCore, epoch: u64, generation: u64) -> bool {
    same_session(core, epoch, generation) && !core.bridge.quick_closed.load(Ordering::Acquire)
}

pub(crate) fn launch(core: Arc<HostCore>, stamp: Stamp, dark: bool, keys: Keys) -> bool {
    if core.bridge.quick_active.swap(true, Ordering::AcqRel) {
        core.bridge.quick_closed.store(true, Ordering::Release);
        return true;
    }
    core.bridge.quick_closed.store(false, Ordering::Release);
    let away = !core.bridge.focus.load(Ordering::Acquire);
    let generation = core.bridge.generation.load(Ordering::Acquire);
    let worker = core.clone();
    let result = std::thread::Builder::new()
        .name("quick-access".into())
        .spawn(move || {
            let session = || same_session(&worker, stamp.epoch, generation);
            let live = || picker_open(&worker, stamp.epoch, generation);
            if live() {
                match interact(&worker, stamp, dark, keys, &live, &session) {
                    Ok(true) if away => {
                        worker.bridge.send(Event::StepBack);
                    }
                    Err(()) if live() => {
                        worker.bridge.send(Event::Activate);
                        worker.bridge.send(Event::QuickStatus(
                            "Quick access could not finish. Open the item in Sesame.",
                        ));
                    }
                    _ => {}
                }
            }
            worker.bridge.quick_active.store(false, Ordering::Release);
        });
    if result.is_err() {
        core.bridge.quick_active.store(false, Ordering::Release);
        return false;
    }
    true
}

struct Window(Arc<Mutex<Child>>);
impl Drop for Window {
    fn drop(&mut self) {
        if let Ok(mut child) = self.0.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn display(value: &str) -> String {
    value.chars().filter(|c|!c.is_control() && !matches!(c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')).take(240).collect()
}

fn selected_row(
    mut rows: Vec<quick::QuickAccessItem>,
    serial: u64,
    id: u64,
    index: usize,
    choice: Option<usize>,
) -> Result<(quick::QuickAccessItem, Option<usize>), ()> {
    if serial == 0
        || id != serial
        || index >= rows.len()
        || choice.is_some_and(|c| c >= rows[index].actions.len())
    {
        return Err(());
    }
    Ok((rows.swap_remove(index), choice))
}

fn interact(
    core: &Arc<HostCore>,
    stamp: Stamp,
    dark: bool,
    keys: Keys,
    live: &(dyn Fn() -> bool + Sync),
    session: &(dyn Fn() -> bool + Sync),
) -> Result<bool, ()> {
    #[cfg(target_os = "linux")]
    let exe = std::path::PathBuf::from("/proc/self/exe");
    #[cfg(not(target_os = "linux"))]
    let exe = std::env::current_exe().map_err(|_| ())?;
    let mut child = Command::new(exe)
        .arg("--quick-window")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| ())?;
    let mut input = child.stdin.take().ok_or(())?;
    let mut output = child.stdout.take().ok_or(())?;
    let window = Window(Arc::new(Mutex::new(child)));
    let deadline = Instant::now() + Duration::from_secs(90);
    let selection = std::thread::scope(|scope| {
        let process = window.0.clone();
        let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done = finished.clone();
        scope.spawn(move || {
            while !done.load(Ordering::Acquire) {
                if !live() || Instant::now() >= deadline {
                    if let Ok(mut child) = process.lock() {
                        let _ = child.kill();
                    }
                    return;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
        });
        let result = (|| {
            let mut rows: Vec<quick::QuickAccessItem> = Vec::new();
            let mut serial = 0;
            while live() && Instant::now() < deadline {
                let Ok(request) = receive::<Request>(&mut output, 4096) else {
                    return Ok(None);
                };
                if !live() || core.current().map_err(|_| ())?.0 != stamp {
                    return Err(());
                }
                match request {
                    Request::Search(id, query) if id > serial && query.len() <= 1024 => {
                        serial = id;
                        rows = quick::search_quick_access_items_in_state(&core.state, &query)
                            .map_err(|_| ())?;
                        if !live() || core.current().map_err(|_| ())?.0 != stamp {
                            return Err(());
                        }
                        let screen = Screen {
                            serial,
                            dark,
                            capture: core.screen_capture().unwrap_or(true),
                            rows: rows
                                .iter()
                                .map(|r| Row {
                                    kind: r.kind.into(),
                                    title: display(&r.title),
                                    subtitle: display(&r.subtitle),
                                    actions: r.actions.iter().map(|a| a.label.to_owned()).collect(),
                                })
                                .collect(),
                        };
                        send(&mut input, &screen)?;
                    }
                    Request::Select(id, index, choice) => {
                        return selected_row(rows, serial, id, index, choice).map(Some);
                    }
                    _ => return Err(()),
                }
            }
            Ok(None)
        })();
        finished.store(true, Ordering::Release);
        result
    })?;
    drop(window);
    let Some((item, choice)) = selection else {
        return Ok(false);
    };
    if Instant::now() >= deadline {
        return Err(());
    }
    finish_selection(core, stamp, &keys, &item, choice, live, session)
}

fn finish_selection(
    core: &HostCore,
    stamp: Stamp,
    keys: &Keys,
    item: &quick::QuickAccessItem,
    choice: Option<usize>,
    live: &dyn Fn() -> bool,
    session: &dyn Fn() -> bool,
) -> Result<bool, ()> {
    if !live() || core.current().map_err(|_| ())?.0 != stamp {
        return Err(());
    }
    let key = *keys.get(item.id.as_str()).ok_or(())?;
    let action = choice
        .map(|index| item.actions.get(index).ok_or(()))
        .transpose()?;
    let Some(action) = action.filter(|field| field.field != "open") else {
        quick::open_quick_access_item_in_state(&core.state, &item.id).map_err(|_| ())?;
        if live() {
            core.bridge
                .send(Event::QuickOpen(stamp.epoch, stamp.revision, key));
        }
        return Ok(false);
    };
    let in_background = core.bridge.copies_in_background.load(Ordering::Acquire);
    if !in_background && !core.bridge.raise(live) {
        return Err(());
    }
    let copy = |in_background| {
        core.write_session(session, |core| {
            if !live() || core.current()?.0 != stamp {
                return Err(Failure::Conflict);
            }
            quick::copy_quick_access_with(
                &core.state,
                &core.presence,
                &item.id,
                action.field,
                |value, expiry| {
                    if !session() || !core.current().is_ok_and(|(current, _)| current == stamp) {
                        return Err("The vault changed.".into());
                    }
                    core.bridge.copy_until(
                        value,
                        u64::from(core.timeouts().1) * 1000,
                        expiry,
                        in_background,
                    )
                },
            )
            .map(|_| core.activity_changed())
            .map_err(refused)
        })
    };
    let mut raised = !in_background;
    match copy(in_background) {
        Err(Failure::Denied) => {
            if !core.bridge.raise(live) {
                return Err(());
            }
            raised = true;
            let Some(answer) = core.bridge.ask(
                "Quick access",
                format!("{} for {}?", action.label, display(&item.title)),
                vec![action.label.into()],
                true,
                live,
            ) else {
                return Ok(false);
            };
            if !live() || core.current().map_err(|_| ())?.0 != stamp {
                return Err(());
            }
            core.accept_proof(Some(answer.proof.clone()))
                .map_err(|_| ())?;
            drop(answer);
            copy(false).map_err(|_| ())?;
        }
        other => other.map_err(|_| ())?,
    }
    if raised {
        core.bridge.send(Event::QuickStatus(
            "Copied. Sesame will clear the clipboard automatically.",
        ));
    }
    Ok(raised)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_frame_rejects_truncation_oversize_and_malformed_requests() {
        let mut bytes = Vec::new();
        send(&mut bytes, &Request::Search(4, "fictional".into())).unwrap();
        assert!(
            matches!(receive::<Request>(&mut bytes.as_slice(),4096),Ok(Request::Search(4,q)) if q=="fictional")
        );
        bytes.pop();
        assert!(receive::<Request>(&mut bytes.as_slice(), 4096).is_err());
        assert!(receive::<Request>(&mut 4097u32.to_le_bytes().as_slice(), 4096).is_err());
        assert!(receive::<Request>(&mut [1, 0, 0, 0, 0xff].as_slice(), 4096).is_err());
        assert_eq!(display("Test\u{202e} item\n"), "Test item");
    }
}

#[cfg(test)]
pub(crate) mod approvals;
#[cfg(test)]
mod browser_prompts;
#[cfg(test)]
mod own_server;
#[cfg(test)]
mod two_devices;
