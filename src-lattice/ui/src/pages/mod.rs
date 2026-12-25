use super::*;
use crate::workflows::WorkflowMsg;

mod activity;
mod authenticator;
mod recovery;
mod tools;

fn workspace(content: El<Msg>) -> El<Msg> {
    el("section")
        .class("workspace utility-workspace")
        .child(content)
}

fn page(page: Page, description: &str, aside: Option<El<Msg>>) -> El<Msg> {
    let (id, title, _) = page.item();
    el("section").class(&format!("{id}-view")).child(
        el("header")
            .class("view-header")
            .child(
                el("div")
                    .child(el("h2").text(title))
                    .children((!description.is_empty()).then(|| el("p").text(description))),
            )
            .children(aside),
    )
}

fn empty(icon_name: &str, title: &str, hint: &str) -> El<Msg> {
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

fn quantity(n: usize, noun: &str) -> String {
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
        .child(el("p").text(detail))
}
