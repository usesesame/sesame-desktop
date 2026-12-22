use super::*;
use std::collections::BTreeMap;

fn host(input: &str) -> Option<String> {
    let url = sesame_core::saved_web_url(input)?;
    let address = url.domain()?;
    let host = address.strip_prefix("www.").unwrap_or(address);
    (host.contains('.')
        && host.split('.').all(|part| {
            !part.is_empty()
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        }))
    .then(|| host.to_string())
}

pub(super) fn name(input: &str) -> String {
    let Some(host) = host(input) else {
        return String::new();
    };
    let mut parts = host.rsplit('.').skip(1);
    let Some(mut label) = parts.next() else {
        return String::new();
    };
    if matches!(label, "co" | "com" | "org" | "net" | "gov" | "edu" | "ac") {
        label = parts.next().unwrap_or(label);
    }
    let mut title = label.replace('-', " ");
    title[..1].make_ascii_uppercase();
    title
}

pub(super) struct Hints {
    pub tags: Vec<String>,
    pub note: Option<String>,
    pub folder: Option<Destination>,
    popular: Vec<String>,
    current: Option<String>,
    sites: Vec<(String, usize)>,
}

impl Hints {
    pub fn new(logins: &[Rc<Login>], exclude: Option<usize>, website: &str) -> Self {
        let mut counts = BTreeMap::new();
        let mut sites = Vec::new();
        for (i, login) in logins.iter().enumerate() {
            if login.deleted || login.kind != backend::RecordKind::Login || Some(i) == exclude {
                continue;
            }
            if let Some(site) = host(&login.site) {
                sites.push((site, i));
            }
            for tag in &login.tags {
                *counts.entry(tag).or_insert(0usize) += 1;
            }
        }
        let mut ranked = counts.into_iter().collect::<Vec<_>>();
        ranked.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let popular: Vec<_> = ranked
            .iter()
            .take(16)
            .map(|(tag, _)| (*tag).clone())
            .collect();
        let mut hints = Self {
            tags: popular.clone(),
            popular,
            note: None,
            folder: None,
            current: None,
            sites,
        };
        hints.update(logins, exclude, website);
        hints
    }

    pub fn update(&mut self, logins: &[Rc<Login>], exclude: Option<usize>, website: &str) {
        let current = host(website);
        if self.current == current {
            return;
        }
        self.current = current;
        self.tags.clear();
        self.note = None;
        self.folder = None;
        let mut folders = BTreeMap::new();
        if let Some(site) = &self.current {
            let subdomain = |a: &str, b: &str| a.strip_suffix(b).is_some_and(|p| p.ends_with('.'));
            for (other, i) in &self.sites {
                if Some(*i) == exclude
                    || !(site == other || subdomain(other, site) || subdomain(site, other))
                {
                    continue;
                }
                let Some(row) = logins.get(*i).filter(|r| !r.deleted) else {
                    continue;
                };
                if let Some(folder) = &row.folder {
                    let key = match folder {
                        Destination::Named(name) => *name,
                        Destination::Stored(saved) => saved.id.as_str(),
                    };
                    let stats = folders.entry(key).or_insert((0usize, 0, folder));
                    stats.0 += 1;
                    stats.1 = stats.1.max(row.used.max(row.changed));
                }
                self.note.get_or_insert_with(|| {
                    format!("You already have {} on this site.", vault_text(&row.title))
                });
                if self.tags.len() < 16 {
                    self.tags.extend(row.tags.iter().take(16).cloned());
                }
            }
        }
        self.folder = folders
            .into_values()
            .max_by_key(|(count, recent, _)| (*count, *recent))
            .map(|(_, _, folder)| folder.clone());
        self.tags.extend(self.popular.iter().cloned());
    }
}

impl Editor {
    pub(super) fn tag_hints(&self) -> Option<El<Msg>> {
        let mut taken = self.fields.tags();
        let choices = self
            .hints
            .tags
            .iter()
            .filter(|tag| {
                if tag.is_empty() || taken.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
                    return false;
                }
                taken.push((*tag).clone());
                true
            })
            .take(5)
            .collect::<Vec<_>>();
        (!choices.is_empty()).then(|| {
            el("div")
                .class("suggestion-note tag-hints")
                .child(el("span").text("Used before"))
                .children(choices.into_iter().enumerate().map(|(i, tag)| {
                    let text = vault_text(tag);
                    self.action(
                        &format!("login-tag-{i}"),
                        &format!("Add tag {text}"),
                        "text-button",
                        Action::AddTag(tag.clone()),
                    )
                    .text(text)
                }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hints_only_count_other_active_logins_on_matching_sites() {
        let row = |site: &str, title: &str, deleted| {
            Rc::new(Login {
                title: title.into(),
                site: site.into(),
                tags: vec![title.into()],
                folder: Some(Destination::Named("Work")),
                deleted,
                ..Default::default()
            })
        };
        let logins = [
            row("harbor.example", "Active", false),
            row("harbor.example", "Removed", true),
            row("notharbor.example", "Unrelated", false),
            row("shop.harbor.example", "Shop", false),
        ];
        let hints = Hints::new(&logins, Some(0), "harbor.example");
        assert_eq!(hints.tags[0], "Shop");
        assert!(!hints.tags.iter().any(|t| t == "Active" || t == "Removed"));
        assert_eq!(hints.folder.unwrap().label(), "Work");
        assert!(hints.note.unwrap().contains("Shop"));
        assert!(
            Hints::new(&logins[..3], Some(0), "harbor.example")
                .note
                .is_none()
        );
    }
}
