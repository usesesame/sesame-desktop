use super::*;
use std::{cell::RefCell, collections::BTreeSet};

#[derive(Clone, Default)]
struct Drawn(Rc<RefCell<BTreeSet<String>>>);

impl TextMeasure for Drawn {
    fn measure(
        &mut self,
        text: &str,
        style: &latticeui::style::computed::ComputedStyle,
        width: Option<f32>,
    ) -> (f32, f32) {
        self.0.borrow_mut().insert(text.into());
        latticeui::layout::FixedAdvance.measure(text, style, width)
    }

    fn forget(&mut self) {
        self.0.borrow_mut().clear();
    }
}

impl Drawn {
    fn holds(&self, text: &str) -> bool {
        self.0.borrow().iter().any(|drawn| drawn.contains(text))
    }
}

type Watched = Runtime<Desktop, Drawn>;

fn watched(model: Desktop) -> (Watched, Drawn) {
    let drawn = Drawn::default();
    let mut rt = Application::new(model).into_runtime(
        stylist(Stylesheet::parse(""), 1120., 760., false),
        drawn.clone(),
    );
    rt.view_mut().update().unwrap();
    (rt, drawn)
}

fn wait(rt: &mut Watched) {
    rt.advance(REVEAL_TIMEOUT);
    rt.view_mut().update().unwrap();
}

fn stored() -> Desktop {
    let (vault, snap, _) = CapableVault::new();
    Desktop::with_records(false, snap, vault).unwrap()
}

#[test]
fn a_password_hidden_on_its_page_is_forgotten() {
    let hides: [fn(&mut Watched); 2] = [|rt| click(rt, "reveal-password"), wait];
    for hide in hides {
        let (mut rt, drawn) = watched(Desktop::scene(false, true, "detail"));
        click(&mut rt, "reveal-password");
        let value = rt.program.workflows.revealed.value.expose().to_owned();
        assert!(drawn.holds(&value));
        hide(&mut rt);
        assert!(!drawn.holds(&value));
    }
}

#[test]
fn a_password_hidden_in_the_login_form_is_forgotten() {
    let hides: [fn(&mut Watched); 2] = [|rt| click(rt, "login-reveal"), wait];
    for hide in hides {
        let (mut rt, drawn) = watched(Desktop::scene(false, true, "detail"));
        click(&mut rt, "edit-login");
        type_secret(&mut rt, "login-password", "fictional-typed-value");
        assert!(!drawn.holds("fictional-typed-value"));
        click(&mut rt, "login-reveal");
        assert!(drawn.holds("fictional-typed-value"));
        hide(&mut rt);
        assert!(!drawn.holds("fictional-typed-value"));
    }
}

#[test]
fn a_saved_password_shown_from_the_login_form_is_forgotten() {
    let (mut rt, drawn) = watched(stored());
    click(&mut rt, "account-0");
    click(&mut rt, "edit-login");
    click(&mut rt, "login-reveal");
    type_secret(&mut rt, "confirm-password", "correct-horse-master-pass");
    click(&mut rt, "confirm-save");
    pump_worker(&mut rt);
    let node = input::node(&rt, "editor-saved-password").unwrap();
    let field = rt.view().doc.element(node).unwrap();
    let value = field.secret.as_ref().unwrap().expose().to_owned();
    assert!(!value.is_empty() && drawn.holds(&value));
    wait(&mut rt);
    assert!(input::node(&rt, "editor-saved-password").is_none());
    assert!(!drawn.holds(&value));
}

#[test]
fn hidden_item_fields_are_forgotten() {
    let mut custom = TypedCreateForm::new(RecordKind::CustomRecord);
    custom.fields.custom = vec![crate::backend::ExtraField {
        label: "Combination".into(),
        hidden: true,
        ..Default::default()
    }];
    let card = TypedCreateForm::new(RecordKind::Card);
    for (mut form, field, show, value) in [
        (
            custom,
            "item-value-0",
            "item-show-0",
            "fictional-combination",
        ),
        (
            card,
            "item-security_code",
            "item-show-security_code",
            "9081",
        ),
    ] {
        let mut model = stored();
        form.stamp = Some(crate::backend::Stamp {
            revision: 1,
            epoch: 1,
        });
        model.workflows.typed_create = Some(form);
        let (mut rt, drawn) = watched(model);
        click(&mut rt, show);
        type_secret(&mut rt, field, value);
        assert!(drawn.holds(value), "{field}");
        click(&mut rt, show);
        assert!(!drawn.holds(value), "{field}");
    }
}

#[test]
fn a_note_emptied_and_then_discarded_is_forgotten() {
    let mut model = stored();
    let item = Rc::make_mut(&mut Rc::make_mut(&mut model.logins)[0]);
    item.kind = RecordKind::SecureNote;
    item.payload = ItemPayload::SecureNote {
        locked: true,
        body: String::new(),
    };
    model.list.open(0);
    let shown = &mut model.workflows.revealed;
    shown.field = Some(SecretField::SecureNoteBody);
    shown.value = Secret::from("Fictional gate code".to_string());
    let (mut rt, drawn) = watched(model);
    assert!(drawn.holds("Fictional gate code"));
    type_secret(&mut rt, "note-text", "");
    assert!(rt.program.workflows.revealed.value.is_empty());
    click(&mut rt, "hide-note");
    assert!(!drawn.holds("Fictional gate code"));
}

#[test]
fn a_secret_hidden_by_a_vault_change_is_forgotten() {
    let mut model = stored();
    model.list.open(0);
    let shown = &mut model.workflows.revealed;
    shown.key = 0;
    shown.field = Some(SecretField::Password);
    shown.value = Secret::from("fictional-old-value".to_string());
    let (mut rt, drawn) = watched(model);
    assert!(drawn.holds("fictional-old-value"));
    rt.sender().send(Msg::Refresh).unwrap();
    pump_worker(&mut rt);
    assert!(!rt.program.has_revealed_secret());
    assert!(!drawn.holds("fictional-old-value"));
}

#[test]
fn generated_passwords_are_forgotten_when_tools_closes() {
    let (mut rt, drawn) = watched(Desktop::scene(false, true, "tools"));
    click(&mut rt, "tools-regenerate");
    let value = rt.program.workflows.tools.generated.expose().to_owned();
    assert!(!value.is_empty() && drawn.holds(&value));
    click(&mut rt, "nav-vault");
    assert!(!drawn.holds(&value));
}
