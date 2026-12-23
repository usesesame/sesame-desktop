use latticeui::view::Action;
use sesame_native_ui::Window;
use std::time::{Duration, Instant};

pub(crate) fn node(window: &Window, id: &str) -> Option<usize> {
    let doc = &window.runtime.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .find(|&n| doc.element(n).is_some_and(|e| e.id.as_deref() == Some(id)))
}

#[track_caller]
pub(crate) fn wait_for(window: &mut Window, condition: impl Fn(&Window) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !condition(window) {
        assert!(
            Instant::now() < deadline,
            "native window did not finish the operation"
        );
        std::thread::sleep(Duration::from_millis(5));
        assert!(
            !window
                .runtime
                .advance(Duration::from_millis(5))
                .session_reset,
            "unexpected session reset"
        );
        window.runtime.view_mut().update().unwrap();
    }
}

pub(crate) fn click(window: &mut Window, id: &str) {
    let target = node(window, id).unwrap_or_else(|| panic!("missing {id}"));
    window.runtime.apply(vec![Action::Click(target)]);
    window.runtime.view_mut().update().unwrap();
}

pub(crate) fn enter(window: &mut Window, id: &str, value: &str) {
    let target = node(window, id).unwrap_or_else(|| panic!("missing {id}"));
    window.runtime.view_mut().focus(Some(target), true);
    window.runtime.apply(vec![Action::Input {
        target,
        value: value.into(),
    }]);
    window.runtime.view_mut().update().unwrap();
}
