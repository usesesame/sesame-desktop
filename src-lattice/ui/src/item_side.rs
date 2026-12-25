use super::*;
use crate::backend::WebsiteMatch;

impl Desktop {
    pub(super) fn item_facts(&self, key: usize) -> Option<El<Msg>> {
        let login = &self.logins[key];
        let row = |id: &str, label: &str, value: El<Msg>| {
            el("div")
                .key(id)
                .class("fact-row")
                .child(el("span").class("fact-name").text(label))
                .child(value)
        };
        let folder = login.folder.as_ref().map(|folder| {
            let collection = match folder {
                Destination::Named(name) => Collection::Folder(name),
                Destination::Stored(folder) => Collection::Stored(folder.clone()),
            };
            row(
                "folder",
                "Folder",
                el("button")
                    .attr("type", "button")
                    .id("open-login-folder")
                    .class("fact-link")
                    .on_click(Msg::Collection(collection))
                    .child(icon("folder", 16, 1.8))
                    .child(el("bdi").text(vault_text(folder.label()))),
            )
        });
        let tags = (!login.tags.is_empty()).then(|| {
            row(
                "tags",
                "Tags",
                el("div")
                    .class("fact-tags")
                    .children(login.tags.iter().enumerate().map(|(index, tag)| {
                        el("button")
                            .key(index)
                            .id(&format!("tag-{index}"))
                            .attr("type", "button")
                            .attr("title", "Show items with this tag")
                            .class("tag-chip")
                            .on_click(Msg::Collection(Collection::Tag(tag.clone())))
                            .child(el("bdi").text(vault_text(tag)))
                    })),
            )
        });
        let filling = login
            .options
            .as_ref()
            .filter(|_| login.kind == backend::RecordKind::Login && !login.site.is_empty())
            .map(|options| {
                let site = login.site.trim_start_matches("https://");
                let rule = match options.matching {
                    WebsiteMatch::Exact if site.chars().count() < 30 => {
                        format!("Only on {}", vault_text(site))
                    }
                    WebsiteMatch::Exact => "Only on this address".to_owned(),
                    WebsiteMatch::Site => "Anywhere on the site".to_owned(),
                    WebsiteMatch::Never => "Off for this login".to_owned(),
                };
                row("login-filling", "Browser filling", el("span").text(rule))
            });
        let rows: Vec<_> = folder.into_iter().chain(tags).chain(filling).collect();
        (!rows.is_empty()).then(|| {
            el("section")
                .key("facts")
                .class("details-section item-facts")
                .child(
                    el("div")
                        .class("section-heading")
                        .child(el("h3").text("Details")),
                )
                .children(rows)
        })
    }
}
