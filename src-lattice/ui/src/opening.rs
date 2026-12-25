use super::*;
use std::f32::consts::TAU;

fn layer(name: &str) -> El<Msg> {
    el("div").class(name)
}

const MARKS: usize = 48;

fn needing_care(affected: usize, count: usize) -> usize {
    (affected * MARKS).div_ceil(count.max(1)).min(MARKS)
}

fn marks(range: std::ops::Range<usize>) -> Option<El<Msg>> {
    let mut path = String::new();
    for index in range {
        let (sin, cos) = (index as f32 / MARKS as f32 * TAU).sin_cos();
        let point = |radius: f32| (80. + sin * radius, 80. - cos * radius);
        let ((x, y), (to_x, to_y)) = (point(64.), point(74.));
        path.push_str(&format!("M{x:.2} {y:.2}L{to_x:.2} {to_y:.2}"));
    }
    if path.is_empty() {
        return None;
    }
    let graphic = Graphic::new(ViewBox::new(0., 0., 160., 160.).unwrap())
        .path(&path)
        .expect("dial marks");
    Some(
        el("svg")
            .attr("focusable", "false")
            .attr("aria-hidden", "true")
            .graphic(Arc::new(graphic)),
    )
}

pub(super) fn dial(affected: usize, count: usize) -> El<Msg> {
    dial_showing(affected, count, widgets::keyhole())
}

pub(super) fn strength_dial(score: Option<u8>) -> El<Msg> {
    let score = usize::from(score.unwrap_or(0)).min(4);
    let lit = match score {
        0 => 0,
        1 => MARKS / 6,
        score => MARKS * score / 4,
    };
    let tone = if score > 2 { "dial-strong" } else { "dial-due" };
    layer("dial")
        .attr("aria-hidden", "true")
        .child(
            layer("dial-marks")
                .children(marks(lit..MARKS).map(|svg| svg.class("dial-quiet")))
                .children(marks(0..lit).map(|svg| svg.class(tone))),
        )
        .child(layer("dial-face").child(widgets::keyhole()))
}

pub(super) fn dial_showing(affected: usize, count: usize, face: El<Msg>) -> El<Msg> {
    let marked = needing_care(affected, count);
    layer("dial")
        .attr("aria-hidden", "true")
        .child(
            layer("dial-marks")
                .children(marks(marked..MARKS).map(|svg| svg.class("dial-quiet")))
                .children(marks(0..marked).map(|svg| svg.class("dial-due"))),
        )
        .child(layer("dial-face").child(face))
}

pub(super) fn dial_lit(good: bool, face: El<Msg>) -> El<Msg> {
    let tone = if good { "dial-strong" } else { "dial-quiet" };
    layer("dial")
        .attr("aria-hidden", "true")
        .child(layer("dial-marks").children(marks(0..MARKS).map(|svg| svg.class(tone))))
        .child(layer("dial-face").child(face))
}

pub(super) fn door_key() -> El<Msg> {
    layer("door-key")
        .attr("aria-hidden", "true")
        .child(widgets::keyhole())
}

pub(super) fn door_steps() -> impl Iterator<Item = El<Msg>> {
    ["step-4", "step-3", "step-2", "step-1", "door-face"]
        .into_iter()
        .map(|step| layer("door-step").class(step).attr("aria-hidden", "true"))
}

pub(super) fn door_opening() -> El<Msg> {
    layer("door-opening").attr("aria-hidden", "true")
}

pub(super) fn door_closing() -> [El<Msg>; 2] {
    [
        layer("closing-room").child(layer("closing-sheet")),
        layer("closing-door"),
    ]
    .map(|part| part.attr("aria-hidden", "true"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dial_marks_the_share_of_logins_that_need_a_look() {
        assert_eq!(needing_care(0, 0), 0);
        assert_eq!(needing_care(0, 12), 0);
        assert_eq!(needing_care(3, 12), MARKS / 4);
        assert_eq!(needing_care(MARKS, MARKS), MARKS);
        assert_eq!(needing_care(0, 90), 0);
        assert_eq!(needing_care(1, 5000), 1);
        assert_eq!(needing_care(45, 90), MARKS / 2);
        assert_eq!(needing_care(90, 90), MARKS);
        assert_eq!(needing_care(3, 0), MARKS);
    }

    #[test]
    fn the_dial_draws_when_every_login_or_none_needs_care() {
        for affected in [0, 1, 5, MARKS] {
            dial(affected, affected.max(5));
        }
    }
}
