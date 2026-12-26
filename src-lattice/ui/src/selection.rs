use super::*;

pub(super) fn marker() -> Child<Msg> {
    memo("selection", (), || {
        el("span")
            .class("segment-marker")
            .attr("aria-hidden", "true")
    })
}

pub fn place_markers<M: TextMeasure>(rt: &mut Runtime<Desktop, M>) {
    if !std::mem::take(&mut rt.program.markers_dirty)
        || rt.program.page.is_none()
        || rt.program.list.pinned_list
    {
        return;
    }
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
        let mut active: Vec<_> = v
            .doc
            .descendants(group)
            .into_iter()
            .filter_map(|n| {
                let e = v.doc.element(n).filter(|e| e.tag == "button")?;
                let highlighted = e.has_class("active");
                (highlighted
                    || e.get_attr("aria-pressed") == Some("true")
                    || e.get_attr("aria-current") == Some("page"))
                .then_some((!highlighted, n))
            })
            .collect();
        active.sort_by_key(|&(plain, _)| plain);
        let position = active.into_iter().find_map(|(_, button)| {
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
        let prev = marker.get_attr("data-placed");
        if prev == Some(&id) && marker.inline_style.as_deref() == Some(&style) {
            continue;
        }
        let moving = prev.is_some_and(|old| old != id);
        v.doc.set_attr(mark, "data-moving", moving.then_some(""));
        v.doc.set_attr(mark, "data-placed", Some(&id));
        v.doc.set_inline_style(mark, Some(&style));
    }
}
