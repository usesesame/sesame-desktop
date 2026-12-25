use super::*;
use latticeui::platform::Button;
use latticeui::view::Action;

#[derive(Default)]
pub(super) struct ListDrag {
    pointer: Option<(f32, f32)>,
    held: Option<Held>,
}

#[derive(Clone, Copy)]
struct Held {
    touch: Option<i32>,
    from: f32,
    width: u32,
}

impl ListDrag {
    pub fn active(&self) -> bool {
        self.held.is_some()
    }
}

pub(super) fn follow<M: TextMeasure>(rt: &mut Runtime<Desktop, M>, event: &Event) -> Option<Reply> {
    let left = |down: bool| matches!(event, Event::PointerButton { button: Button::Left, pressed } if *pressed == down);
    match *event {
        Event::PointerMoved { x, y } => {
            rt.program.list_drag.pointer = Some((x, y));
            drag(rt, None, x)
        }
        Event::TouchMoved { id, x, .. } => drag(rt, Some(id), x),
        Event::TouchDown { id, x, y } => grab(rt, Some(id), x, y),
        _ if left(true) => {
            let (x, y) = rt.program.list_drag.pointer?;
            grab(rt, None, x, y)
        }
        _ if left(false) => release(rt, None),
        Event::TouchUp { id } => release(rt, Some(id)),
        Event::TouchCancel | Event::Focus(false) => {
            let touch = rt.program.list_drag.held?.touch;
            release(rt, touch)
        }
        _ => None,
    }
}

fn grab<M: TextMeasure>(
    rt: &mut Runtime<Desktop, M>,
    touch: Option<i32>,
    x: f32,
    y: f32,
) -> Option<Reply> {
    let divider = input::node(rt, "list-resizer")?;
    if rt.view().hit_test(x, y) != Some(divider) {
        return None;
    }
    let width = rt.program.list_width;
    rt.program.list_drag.held = Some(Held {
        touch,
        from: x,
        width,
    });
    resize(rt, width)
}

fn drag<M: TextMeasure>(rt: &mut Runtime<Desktop, M>, touch: Option<i32>, x: f32) -> Option<Reply> {
    let held = rt
        .program
        .list_drag
        .held
        .filter(|held| held.touch == touch)?;
    let moved = (x - held.from) / rt.program.scale;
    let width = (held.width as f32 + moved).round().max(0.) as u32;
    resize(rt, width)
}

fn release<M: TextMeasure>(rt: &mut Runtime<Desktop, M>, touch: Option<i32>) -> Option<Reply> {
    rt.program
        .list_drag
        .held
        .take_if(|held| held.touch == touch)?;
    let width = rt.program.list_width;
    resize(rt, width)
}

fn resize<M: TextMeasure>(rt: &mut Runtime<Desktop, M>, width: u32) -> Option<Reply> {
    let Some(target) = input::node(rt, "list-resizer") else {
        rt.program.list_drag.held = None;
        return None;
    };
    let digits = width.to_string();
    let mut value = Secret::with_capacity(digits.len());
    value.push_str(&digits);
    Some(rt.apply(vec![Action::Input { target, value }]))
}
