use super::*;
use crate::approval::{Display, Event as Live, Offer, Reply};
use crate::shown_secrets::Shown;
use std::{cell::RefCell, collections::BTreeSet, sync::atomic::AtomicBool};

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
    assert!(!drawn.holds("Fictional gate code"));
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

fn drawn_in_one_run() -> Desktop {
    let mut model = Desktop::scene(false, true, "tools");
    let options = &mut model.workflows.tools.password_opts;
    options.digits = false;
    options.symbols = false;
    model
}

#[test]
fn generated_passwords_are_forgotten_when_tools_closes() {
    let (mut rt, drawn) = watched(drawn_in_one_run());
    click(&mut rt, "tools-regenerate");
    let value = rt.program.workflows.tools.generated.expose().to_owned();
    assert!(!value.is_empty() && drawn.holds(&value));
    click(&mut rt, "nav-vault");
    assert!(!drawn.holds(&value));

    click(&mut rt, "nav-tools");
    let value = rt.program.workflows.tools.generated.expose().to_owned();
    assert!(drawn.holds(&value));
    click(&mut rt, crate::workflows::Tool::Strength.id());
    assert!(!drawn.holds(&value));
}

#[test]
fn a_generated_password_that_leaves_the_recent_list_is_forgotten() {
    let (mut rt, drawn) = watched(Desktop::scene(false, true, "tools"));
    click(&mut rt, "tools-regenerate");
    let value = rt.program.workflows.tools.generated.expose().to_owned();
    for _ in 0..5 {
        click(&mut rt, "tools-regenerate");
    }
    assert!(!value.is_empty() && drawn.holds(&value));
    click(&mut rt, "tools-regenerate");
    assert!(!drawn.holds(&value));
}

pub(super) fn offer(id: u64) -> (Offer, mpsc::Receiver<Reply>) {
    let (reply, answer) = mpsc::sync_channel(1);
    let offer = Offer {
        id,
        title: "Fictional prompt".into(),
        detail: String::new(),
        origin: String::new(),
        caution: String::new(),
        choices: vec![],
        entry: None,
        extra: None,
        ends: None,
        proof: false,
        sync: true,
        decline: "Not now",
        display: None,
        remember: None,
        active: AtomicBool::new(true),
        reply,
    };
    (offer, answer)
}

#[test]
fn a_code_shown_in_a_prompt_is_forgotten_when_the_prompt_closes() {
    let (mut rt, drawn) = watched(stored());
    let (mut offer, _answer) = offer(7);
    offer.display = Some(Display::Code("fictional-pairing-code".into()));
    rt.sender()
        .send(Msg::Live(Live::Show(Arc::new(offer))))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert!(rt.program.shown_secrets().contains(&Shown::Prompt(7)));
    assert!(drawn.holds("fictional-pairing-code"));
    click(&mut rt, "live-decline");
    assert!(!drawn.holds("fictional-pairing-code"));
}

#[test]
fn a_custom_login_field_switched_to_hidden_is_forgotten() {
    let (mut rt, drawn) = watched(Desktop::scene(false, true, "detail"));
    click(&mut rt, "edit-login");
    click(&mut rt, "login-add-field");
    type_secret(&mut rt, "extra-value-0", "fictional-answer");
    assert!(drawn.holds("fictional-answer"));
    click(&mut rt, "extra-hidden-0");
    assert!(!drawn.holds("fictional-answer"));
}

#[test]
fn a_shown_value_that_is_replaced_or_covered_is_forgotten() {
    let (mut rt, drawn) = watched(Desktop::scene(false, true, "detail"));
    click(&mut rt, "edit-login");
    click(&mut rt, "login-add-field");
    type_secret(&mut rt, "extra-value-0", "fictional-answer");
    assert!(drawn.holds("fictional-answer"));
    type_secret(&mut rt, "extra-value-0", "fictional-change");
    assert!(!drawn.holds("fictional-answer") && drawn.holds("fictional-change"));
    click(&mut rt, "editor-close");
    assert!(rt.program.editing());
    assert!(!drawn.holds("fictional-change"));
}

#[test]
fn a_code_left_out_by_a_search_is_forgotten() {
    fn holds_a_code(drawn: &Drawn) -> bool {
        drawn.0.borrow().iter().any(|text| {
            text.chars().filter(char::is_ascii_digit).count() == 6
                && text
                    .chars()
                    .all(|c| c.is_ascii_digit() || c.is_whitespace())
        })
    }
    let (mut rt, drawn) = watched(Desktop::scene(false, true, "authenticator"));
    assert!(holds_a_code(&drawn));
    type_into(&mut rt, "totp-search", "nothing like it");
    assert!(input::node(&rt, "totp-copy-0").is_none());
    assert!(!holds_a_code(&drawn));
}

#[test]
fn a_custom_item_field_switched_to_hidden_is_forgotten() {
    let mut model = stored();
    let mut form = TypedCreateForm::new(RecordKind::CustomRecord);
    form.stamp = Some(crate::backend::Stamp {
        revision: 1,
        epoch: 1,
    });
    form.fields.custom = vec![crate::backend::ExtraField {
        hidden: false,
        ..Default::default()
    }];
    model.workflows.typed_create = Some(form);
    let (mut rt, drawn) = watched(model);
    type_secret(&mut rt, "item-value-0", "fictional-answer");
    assert!(drawn.holds("fictional-answer"));
    click(&mut rt, "item-secret-0");
    assert!(!drawn.holds("fictional-answer"));
}

#[test]
fn an_item_form_keeps_notes_and_tags_behind_more_options() {
    fn expanded(rt: &Runtime<Desktop, Drawn>) -> Option<String> {
        rt.view()
            .doc
            .element(input::node(rt, "item-more")?)?
            .get_attr("aria-expanded")
            .map(str::to_string)
    }
    fn form(kind: RecordKind, notes: &str) -> TypedCreateForm {
        let mut form = TypedCreateForm::new(kind);
        form.stamp = Some(crate::backend::Stamp {
            revision: 1,
            epoch: 1,
        });
        let saved = [crate::backend::StoredField {
            key: Some("notes"),
            label: "Notes".into(),
            value: notes.into(),
            slot: None,
            date: false,
        }];
        form.load_stored(&saved, &[]);
        form
    }
    let mut model = stored();
    model.workflows.typed_create = Some(form(RecordKind::Card, ""));
    let (mut rt, _) = watched(model);
    assert_eq!(expanded(&rt).as_deref(), Some("false"));
    click(&mut rt, "item-more");
    assert_eq!(expanded(&rt).as_deref(), Some("true"));
    click(&mut rt, "item-show-number");
    click(&mut rt, "typed-cancel");
    assert!(rt.program.workflows.typed_create.is_none());

    let mut model = stored();
    model.workflows.typed_create = Some(form(RecordKind::Card, "Fictional note"));
    let (rt, _) = watched(model);
    assert_eq!(expanded(&rt).as_deref(), Some("true"));

    let mut model = stored();
    model.workflows.typed_create = Some(form(RecordKind::CustomRecord, ""));
    let (rt, _) = watched(model);
    assert!(expanded(&rt).is_none());
    assert!(input::node(&rt, "item-notes").is_some());
}

#[test]
fn an_ssh_key_in_a_discarded_form_is_forgotten() {
    let mut model = stored();
    let mut form = TypedCreateForm::new(RecordKind::SshKey);
    form.stamp = Some(crate::backend::Stamp {
        revision: 1,
        epoch: 1,
    });
    model.workflows.typed_create = Some(form);
    let (mut rt, drawn) = watched(model);
    type_secret(&mut rt, "item-private_key", "fictional-key-text");
    assert!(drawn.holds("fictional-key-text"));
    click(&mut rt, "typed-cancel");
    click(&mut rt, "typed-discard");
    assert!(rt.program.workflows.typed_create.is_none());
    assert!(!drawn.holds("fictional-key-text"));
}

#[test]
fn every_place_that_shows_a_kit_or_code_is_watched() {
    type Show = fn(&mut Desktop);
    let places: [(Show, Shown); 6] = [
        (
            |model| model.page = Some(Page::Authenticator),
            Shown::Page(Page::Authenticator),
        ),
        (|model| model.list.open(1), Shown::Item(1)),
        (
            |model| model.workflows.setup.stage = SetupStage::RecoveryKit,
            Shown::SetupKit,
        ),
        (
            |model| {
                model.integrations.sync.key_rotation =
                    crate::integrations::KeyRotationStage::Prepared {
                        new_kit: Secret::new(),
                    }
            },
            Shown::RotationKit,
        ),
        (
            |model| model.integrations.sync.pairing_code = Some(Secret::new()),
            Shown::PairingCode,
        ),
        (|model| model.begin_edit(None), Shown::LoginForm(1)),
    ];
    for (show, shown) in places {
        let mut model = Desktop::scene(false, true, "grid");
        assert!(!model.shown_secrets().contains(&shown), "{shown:?}");
        show(&mut model);
        assert!(model.shown_secrets().contains(&shown), "{shown:?}");
    }
}

#[test]
fn passwords_passed_on_the_way_to_a_length_are_forgotten() {
    let drawn = Drawn::default();
    let mut rt = Application::new(drawn_in_one_run()).into_runtime(
        stylist(
            Stylesheet::parse(&crate::assets::styles()),
            1260.,
            844.,
            false,
        ),
        drawn.clone(),
    );
    rt.view_mut().update().unwrap();
    click(&mut rt, "tools-regenerate");
    let first = rt.program.workflows.tools.generated.expose().to_owned();
    let slider = input::node(&rt, "tools-range").unwrap();
    let track = rt.view().visible_bounds(slider).unwrap();
    let slide = |rt: &mut Watched, length: usize, press: Option<bool>| {
        let share = (length - 8) as f32 / 56.;
        let x = track.x + 13. + share * (track.width - 26.);
        let y = track.y + track.height / 2.;
        crate::dispatch(rt, &Event::PointerMoved { x, y });
        if let Some(pressed) = press {
            let button = latticeui::platform::Button::Left;
            crate::dispatch(rt, &Event::PointerButton { button, pressed });
        }
        rt.view_mut().update().unwrap();
        let tools = &rt.program.workflows.tools;
        assert_eq!(tools.password_opts.length, length);
        tools.generated.expose().to_owned()
    };
    let passed = [
        slide(&mut rt, 30, Some(true)),
        slide(&mut rt, 31, None),
        slide(&mut rt, 32, None),
    ];
    assert!(drawn.holds(&passed[2]));
    let last = slide(&mut rt, 33, None);
    slide(&mut rt, 33, Some(false));
    assert!(!first.is_empty() && drawn.holds(&first) && drawn.holds(&last));
    for value in passed {
        assert!(!drawn.holds(&value));
    }
}

const TYPED: &str = "fictional-typed-value";

fn lose_focus(rt: &mut Watched) {
    let away = crate::approval::Event::Focus(false);
    rt.sender().send(Msg::Live(away)).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
}

#[test]
fn what_was_typed_at_the_door_is_forgotten_when_hidden() {
    let hides: [fn(&mut Watched); 4] = [
        |rt| click(rt, "door-peek"),
        lose_focus,
        |rt| click(rt, "unlock-method-recovery"),
        |rt| click(rt, "unlock-vault"),
    ];
    for hide in hides {
        let (mut rt, drawn) = watched(Desktop::scene(false, true, "locked"));
        click(&mut rt, "door-peek");
        assert!(!rt.program.unlock.peek);
        type_secret(&mut rt, PASSWORD_ID, TYPED);
        assert!(!drawn.holds(TYPED));
        click(&mut rt, "door-peek");
        assert!(drawn.holds(TYPED));
        hide(&mut rt);
        rt.view_mut().update().unwrap();
        assert!(!rt.program.unlock.peek);
        assert!(!drawn.holds(TYPED));
    }
}

#[test]
fn a_password_shown_in_the_strength_check_is_forgotten_when_hidden() {
    let hides: [fn(&mut Watched); 4] = [
        |rt| click(rt, "tools-peek"),
        lose_focus,
        |rt| click(rt, "tools-clear"),
        |rt| click(rt, "tools-mode-password"),
    ];
    for hide in hides {
        let (mut rt, drawn) = watched(Desktop::scene(false, true, "tools-strength"));
        assert!(input::node(&rt, "tools-clear").is_none());
        click(&mut rt, "tools-peek");
        assert!(!rt.program.workflows.tools.peek);
        type_secret(&mut rt, "tools-check", TYPED);
        assert!(!drawn.holds(TYPED));
        click(&mut rt, "tools-peek");
        assert!(drawn.holds(TYPED));
        hide(&mut rt);
        assert!(!rt.program.workflows.tools.peek);
        assert!(!drawn.holds(TYPED));
    }
}

#[test]
fn a_master_password_shown_for_a_change_is_hidden_again() {
    let hides: [fn(&mut Watched); 5] = [
        |rt| click(rt, "export-proof-show"),
        lose_focus,
        |rt| click(rt, "export-cancel"),
        |rt| click(rt, "nav-trash"),
        |rt| type_secret(rt, "export-proof", ""),
    ];
    for hide in hides {
        let (mut rt, drawn) = watched(crate::design_sheet::real_vault(false, true));
        crate::start(&mut rt);
        pump_worker(&mut rt);
        click(&mut rt, "nav-backups");
        click(&mut rt, "backup-save-copy");
        pump_worker(&mut rt);
        assert!(input::node(&rt, "export-proof-show").is_some());
        let shown = |rt: &Watched| rt.program.store.connected.proof_shown;
        click(&mut rt, "export-proof-show");
        assert!(!shown(&rt));
        type_secret(&mut rt, "export-proof", TYPED);
        assert!(!drawn.holds(TYPED));
        click(&mut rt, "export-proof-show");
        assert!(shown(&rt) && drawn.holds(TYPED));
        hide(&mut rt);
        rt.view_mut().update().unwrap();
        assert!(!shown(&rt));
        assert!(!drawn.holds(TYPED));
    }
}
