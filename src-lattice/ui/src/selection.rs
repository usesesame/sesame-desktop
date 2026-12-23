use super::*;

pub(super) fn marker() -> Child<Msg> {
    segment(None)
}

pub(super) fn segment(position: Option<String>) -> Child<Msg> {
    memo("selection", (), move || {
        let marker = el("span")
            .class("segment-marker")
            .attr("aria-hidden", "true");
        if let Some(style) = position {
            marker.style(&style)
        } else {
            marker
        }
    })
}

pub fn place_markers<M: TextMeasure>(rt: &mut Runtime<Desktop, M>) {
    if !std::mem::take(&mut rt.program.markers_dirty)
        || rt.program.page.is_none()
        || rt.program.list.pinned_list
    {
        return;
    }
    let mut positions = rt.program.segment_positions.clone();
    let v = rt.view_mut();
    if v.update().is_err() {
        return;
    }
    for mark in v.doc.descendants(v.doc.root()) {
        let Some(marker) = v
            .doc
            .element(mark)
            .filter(|e| e.has_class("segment-marker"))
        else {
            continue;
        };
        let Some(group) = v.doc.parent(mark) else {
            continue;
        };
        let active = v.doc.descendants(group).into_iter().find(|&n| {
            v.doc.element(n).is_some_and(|e| {
                e.tag == "button"
                    && (e.has_class("active")
                        || e.get_attr("aria-pressed") == Some("true")
                        || e.get_attr("aria-current") == Some("page"))
            })
        });
        let position = active.and_then(|button| {
            let frame = v.frame()?;
            let parent = frame.layout.get(group)?.padding_box();
            let rect = frame.layout.get(button)?.border_box;
            let (dx, dy) = v.scroll_offset(group);
            let x = rect.x - parent.x + dx;
            let y = rect.y - parent.y + dy;
            (rect.width > 0. && rect.height > 0.).then(|| {
                (
                    button.to_string(),
                    format!(
                        "transform:translate({x}px,{y}px);width:{}px;height:{}px",
                        rect.width, rect.height
                    ),
                )
            })
        });
        let Some((id, style)) = position else {
            v.doc.set_attr(mark, "data-placed", None);
            v.doc.set_attr(mark, "data-moving", None);
            v.doc.set_inline_style(mark, None);
            continue;
        };
        if let Some(group) = v
            .doc
            .element(group)
            .filter(|e| e.has_class("vault-segments"))
        {
            positions[usize::from(!group.has_class("collections"))] = Some(style.clone());
        }
        let prev = marker.get_attr("data-placed");
        if prev == Some(&id) && marker.inline_style.as_deref() == Some(&style) {
            continue;
        }
        let moving = prev.is_some_and(|old| old != id);
        v.doc.set_attr(mark, "data-moving", moving.then_some(""));
        v.doc.set_attr(mark, "data-placed", Some(&id));
        v.doc.set_inline_style(mark, Some(&style));
    }
    rt.program.segment_positions = positions;
}
