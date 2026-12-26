use super::*;
use crate::workflows::WorkflowMsg;

mod activity;
mod authenticator;
mod recovery;
mod tools;

struct Sheet {
    title: Option<[Option<El<Msg>>; 2]>,
    body: El<Msg>,
}

impl Sheet {
    fn child(mut self, child: impl Into<Child<Msg>>) -> Self {
        self.body = self.body.child(child);
        self
    }

    fn children<C: Into<Child<Msg>>>(mut self, children: impl IntoIterator<Item = C>) -> Self {
        self.body = self.body.children(children);
        self
    }
}

impl From<El<Msg>> for Sheet {
    fn from(body: El<Msg>) -> Self {
        Self { title: None, body }
    }
}

fn workspace(sheet: impl Into<Sheet>) -> El<Msg> {
    let sheet = sheet.into();
    el("section")
        .class("workspace utility-workspace")
        .child(match sheet.title {
            None => sheet.body,
            Some([head, lead]) => el("section")
                .class("titled-view")
                .children(head)
                .children(lead)
                .child(sheet.body),
        })
}

fn page(page: Page, description: &str, aside: Option<El<Msg>>) -> Sheet {
    let (id, title, _) = page.item();
    let about = (!description.is_empty()).then(|| el("p").text(description));
    if page.home() != Page::History {
        let view = el("section")
            .class(&format!("{id}-view"))
            .child(
                el("header")
                    .class("view-header")
                    .child(el("div").child(el("h2").text(title)))
                    .children(aside),
            )
            .children(about.map(|about| el("div").class("page-lead").child(about)));
        return view.into();
    }
    let lead = (about.is_some() || aside.is_some()).then(|| {
        el("div")
            .key(format!("lead-{id}"))
            .class("page-lead")
            .children(about)
            .children(aside)
    });
    let head = el("header")
        .key("head")
        .class("view-header")
        .child(el("div").child(el("h2").text(Page::History.item().1)))
        .child(history_tabs(page));
    Sheet {
        title: Some([Some(head), lead]),
        body: el("div").key(id).class(&format!("page-body {id}-view")),
    }
}

fn history_tabs(shown: Page) -> El<Msg> {
    let tab = |id: &str, label: &str, page: Page| {
        el("button")
            .key(id)
            .id(id)
            .attr("type", "button")
            .class_if("active", shown == page)
            .attr_if("aria-current", "page", shown == page)
            .on_click(Msg::Navigate(page))
            .text(label)
    };
    el("nav")
        .class("page-tabs")
        .attr("aria-label", "History")
        .child(selection::marker())
        .child(tab("history-versions", "Versions", Page::History))
        .child(tab("nav-activity", "Activity", Page::Activity))
}

pub(super) fn empty(icon_name: &str, title: &str, hint: &str) -> El<Msg> {
    el("section")
        .class("item-empty-state")
        .child(icon(icon_name, 32, 1.7))
        .child(el("h2").text(title))
        .child(el("p").text(hint))
}

fn action(id: &str, class: &str, msg: WorkflowMsg) -> El<Msg> {
    el("button")
        .id(id)
        .attr("type", "button")
        .class(class)
        .on_click(Msg::Workflow(msg))
}

fn button(id: &str, title: &str, msg: WorkflowMsg) -> El<Msg> {
    action(id, "secondary-button", msg).text(title)
}

fn primary(id: &str, title: &str, msg: WorkflowMsg) -> El<Msg> {
    action(id, "primary-button", msg).text(title)
}

fn symbol(id: &str, name: &str, label: &str, msg: WorkflowMsg) -> El<Msg> {
    action(id, "icon-button", msg)
        .attr("aria-label", label)
        .attr("title", label)
        .child(icon(name, 17, 1.8))
}

fn notice(message: &str) -> El<Msg> {
    el("p")
        .class("activity-notice")
        .attr("role", "status")
        .text(message)
}

pub(crate) fn quantity(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

pub(super) fn form_card(form: El<Msg>) -> El<Msg> {
    el("div")
        .class("settings-list")
        .key("form")
        .child(form.class("workflow-form settings-form"))
}

pub(super) fn setting(title: &str, detail: &str) -> El<Msg> {
    el("div")
        .class("setting-copy")
        .child(el("strong").text(title))
        .children((!detail.is_empty()).then(|| el("p").text(detail)))
}
