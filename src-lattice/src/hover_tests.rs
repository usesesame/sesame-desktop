use super::test_window::node;
use sesame_native_ui::{Page, Window, load, stylist};
use std::time::Duration;

#[test]
fn hover_reuses_layout_respects_motion_preferences_and_preserves_clicks() {
    use latticeui::{
        dom::State,
        platform::{App, Button, Event},
        raster::Canvas,
        style::value::Rgba,
    };
    use sesame_native_ui::{Application, Desktop};
    for reduced in [false, true] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let assets = load(path.parent().unwrap()).unwrap();
        let mut style = stylist(assets.sheet, 1280., 820., false);
        style.env.reduced_motion = reduced;
        let mut w =
            Application::new(Desktop::overview(false, true, 2000)).window(style, assets.text);
        let mut c = Canvas::new(1280, 820, 1., Rgba::WHITE);
        for _ in 0..2 {
            w.runtime.advance(Duration::from_secs(1));
            w.draw(&mut c);
        }
        let nav = node(&w, "nav-security").unwrap();
        let center = |w: &Window, n| {
            let b = w
                .runtime
                .view()
                .frame()
                .unwrap()
                .layout
                .get(n)
                .unwrap()
                .border_box;
            Event::PointerMoved {
                x: b.x + b.width * 0.5,
                y: b.y + b.height * 0.5,
            }
        };
        let nav_center = center(&w, nav);
        w.event(&nav_center);
        w.draw(&mut c);
        assert!(w.runtime.view().doc.state(nav).contains(State::HOVER));
        assert_eq!(w.runtime.view().motion().transition_count() > 0, !reduced);
        w.runtime.advance(Duration::from_millis(45));
        w.draw(&mut c);
        assert_eq!(w.runtime.view().motion().transition_count() > 0, !reduced);
        let doc = &w.runtime.view().doc;
        let row = doc
            .descendants(doc.root())
            .into_iter()
            .find(|&n| {
                doc.element(n)
                    .is_some_and(|e| e.has_class("entry-row-main"))
            })
            .unwrap();
        w.event(&center(&w, row));
        w.draw(&mut c);
        assert!(w.runtime.view().doc.state(row).contains(State::HOVER));
        let frame = w.runtime.view().frame().unwrap();
        assert!(frame.layout_reused);
        assert!(
            frame.styles.restyled() < 64,
            "hover restyled {} nodes",
            frame.styles.restyled()
        );
        w.event(&Event::PointerLeft);
        w.draw(&mut c);
        assert!(!w.runtime.view().doc.state(row).contains(State::HOVER));
        w.runtime.advance(Duration::from_secs(1));
        w.draw(&mut c);
        assert_eq!(w.runtime.view().motion().transition_count(), 0);
        w.event(&nav_center);
        for pressed in [true, false] {
            w.event(&Event::PointerButton {
                button: Button::Left,
                pressed,
            });
        }
        assert_eq!(w.runtime.program.page(), Some(Page::Security));
    }
}
