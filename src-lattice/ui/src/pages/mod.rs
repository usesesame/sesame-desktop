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
    let view = el("section").class(&format!("{id}-view"));
    let about = (!description.is_empty()).then(|| el("p").text(description));
    if page.home() != Page::History {
        return view
            .child(
                el("header")
                    .class("view-header")
                    .child(el("div").child(el("h2").text(title)))
                    .children(aside),
            )
            .children(about.map(|about| el("div").class("page-lead").child(about)));
    }
    let lead = about.is_some() || aside.is_some();
    view.child(
        el("header")
            .class("view-header")
            .child(el("div").child(el("h2").text(Page::History.item().1)))
            .child(history_tabs(page)),
    )
    .children(lead.then(|| el("div").class("page-lead").children(about).children(aside)))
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
        .child(tab("nav-backups", "Backups", Page::Backups))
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
        .children((!detail.is_empty()).then(|| el("p").text(detail)))
}
