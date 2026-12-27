use super::*;

fn waiting() -> TestRt {
    let mut rt = make_runtime(Desktop::scene(false, true, "pin"));
    assert_eq!(rt.program.workflows.unlock_method, UnlockMethod::Pin);
    rt.view_mut().update().unwrap();
    rt
}

fn typed(rt: &TestRt) -> &str {
    rt.program.workflows.unlock_pin.expose()
}

fn press(rt: &mut TestRt, digits: &str) {
    for digit in digits.chars() {
        click(rt, &format!("pin-key-{digit}"));
    }
}

#[test]
fn the_keypad_and_the_keyboard_fill_the_same_pin() {
    let mut rt = waiting();
    press(&mut rt, "13");
    crate::dispatch(
        &mut rt,
        &Event::Key(KeyEvent {
            key: Key::Char('5'),
            pressed: true,
            repeat: false,
            text: Some("5".into()),
            modifiers: Modifiers::default(),
        }),
    );
    rt.view_mut().update().unwrap();
    press(&mut rt, "7");
    assert_eq!(typed(&rt), "1357");
    click(&mut rt, "pin-key-erase");
    assert_eq!(typed(&rt), "135");
    assert_eq!(input::node(&rt, "unlock-pin"), rt.view().focused());
}

#[test]
fn a_pin_takes_twelve_digits_and_nothing_else() {
    let mut rt = waiting();
    type_secret(&mut rt, "unlock-pin", "12 ab-34٣5");
    assert_eq!(typed(&rt), "12345");
    press(&mut rt, "678901234");
    assert_eq!(typed(&rt), "123456789012");
    type_secret(&mut rt, "unlock-pin", "98765432109876");
    assert_eq!(typed(&rt), "987654321098");
}

#[test]
fn keypad_presses_count_only_while_a_pin_is_asked_for() {
    let tap = |rt: &mut TestRt, digit| {
        let key = WorkflowMsg::PinKey(PinKey::Digit(digit));
        rt.program.handle_workflow(key, &mut Context::default());
    };
    let mut rt = waiting();
    click(&mut rt, "unlock-method-password");
    tap(&mut rt, 4);
    assert_eq!(typed(&rt), "");

    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    rt.program.workflows.unlock_method = UnlockMethod::Pin;
    tap(&mut rt, 4);
    assert_eq!(typed(&rt), "");

    let mut rt = waiting();
    tap(&mut rt, 12);
    assert_eq!(typed(&rt), "");
    tap(&mut rt, 4);
    assert_eq!(typed(&rt), "4");
}

#[test]
fn a_wrong_pin_from_the_keypad_still_counts_as_an_attempt() {
    let mut rt = waiting();
    let before = rt.program.workflows.security_prefs.pin_attempts;
    press(&mut rt, "0000");
    click(&mut rt, "pin-key-open");
    assert_eq!(rt.program.workflows.security_prefs.pin_attempts, before + 1);
    assert!(rt.program.page.is_none());
    assert_eq!(typed(&rt), "");
    assert!(rt.program.unlock.error.is_some());
}

#[test]
fn a_keypad_digit_never_reaches_a_debug_log() {
    for digit in 0..10 {
        let said = format!("{:?}", WorkflowMsg::PinKey(PinKey::Digit(digit)));
        assert!(!said.contains(|c: char| c.is_ascii_digit()), "{said}");
    }
}

struct KnownPin(bool);

impl backend::SignIn for KnownPin {
    fn open(&mut self, _: Secret, _: &dyn Fn() -> bool) -> Result<backend::Admission, Failure> {
        Ok(backend::Admission::Complete)
    }
    fn create(&mut self, _: Secret, _: &dyn Fn() -> bool) -> Result<Secret, Failure> {
        Err(Failure::Denied)
    }
    fn replace_pending_kit(&mut self, _: &dyn Fn() -> bool) -> Result<Secret, Failure> {
        Err(Failure::Denied)
    }
    fn confirm(&mut self, _: Secret, _: &dyn Fn() -> bool) -> Result<(), Failure> {
        Err(Failure::Denied)
    }
    fn pin_enabled(&self) -> Result<bool, Failure> {
        Ok(self.0)
    }
    fn change_pin(
        &mut self,
        _: backend::PinChange,
        _: &dyn Fn() -> bool,
    ) -> Result<backend::PinOutcome, Failure> {
        Ok(backend::PinOutcome::Enabled)
    }
}

fn locked_with_pin(set: bool) -> (TestRt, HostSession, Arc<Mutex<CapableVaultState>>) {
    let (vault, _, state) = CapableVault::new();
    let access = Some(Box::new(KnownPin(set)) as Box<dyn backend::SignIn>);
    let model = Desktop::locked_with_access(false, vault, access, None);
    let (rt, host) = make_monitored_runtime(model);
    (rt, host, state)
}

fn enter_pin(rt: &mut TestRt, pin: &str) {
    type_secret(rt, "unlock-pin", pin);
    click(rt, "unlock-pin-submit");
    pump_worker(rt);
}

fn lock_again(rt: &mut TestRt) {
    assert_eq!(rt.program.page, Some(Page::Vault));
    rt.sender().send(Msg::Lock).unwrap();
    pump_worker(rt);
    assert!(rt.program.page.is_none());
}

fn asked_for(rt: &TestRt) -> (&'static str, bool) {
    let field = rt.program.unlock_target();
    let node = input::node(rt, field);
    (field, node.is_some() && node == rt.view().focused())
}

#[test]
fn a_vault_with_a_pin_asks_for_it_first_at_every_lock() {
    let (mut rt, _host, _state) = locked_with_pin(true);
    crate::start(&mut rt);
    assert_eq!(asked_for(&rt), ("unlock-pin", true));
    enter_pin(&mut rt, "246810");
    lock_again(&mut rt);
    assert_eq!(asked_for(&rt), ("unlock-pin", true));

    let (mut rt, _host, _state) = locked_with_pin(false);
    crate::start(&mut rt);
    assert_eq!(asked_for(&rt), ("master-password", true));
    assert!(input::node(&rt, "unlock-method-pin").is_none());
}

#[test]
fn a_pin_that_cannot_be_checked_hands_over_to_the_master_password() {
    let (mut rt, _host, state) = locked_with_pin(true);
    let key = std::mem::take(&mut state.lock().unwrap().pin);
    enter_pin(&mut rt, "246810");
    assert_eq!(asked_for(&rt), ("master-password", true));
    assert!(rt.program.unlock.error.is_none());
    let said = rt.program.unlock.note.as_deref().unwrap();
    assert!(said.contains("Use your master password"), "{said}");
    assert_eq!(rt.program.workflows.security_prefs.pin_attempts, 0);
    assert!(rt.program.workflows.unlock_pin.is_empty());

    type_secret(&mut rt, "master-password", "correct-horse-master-pass");
    click(&mut rt, "unlock-vault");
    pump_worker(&mut rt);
    lock_again(&mut rt);
    assert_eq!(asked_for(&rt), ("master-password", true));

    state.lock().unwrap().pin = key;
    rt.program.unlock.note = Some("Backup restored.".into());
    click(&mut rt, "unlock-method-pin");
    assert!(rt.program.unlock.note.is_none());
    enter_pin(&mut rt, "246810");
    lock_again(&mut rt);
    assert_eq!(asked_for(&rt), ("unlock-pin", true));
}

#[test]
fn a_pin_sent_too_early_stays_on_the_pin_page() {
    let (mut rt, _host, _state) = locked_with_pin(true);
    for pin in ["1", "135", "24681"] {
        enter_pin(&mut rt, pin);
        assert_eq!(asked_for(&rt), ("unlock-pin", true));
        assert_eq!(typed(&rt), pin);
        let error = rt.program.unlock.error.as_deref();
        assert_eq!(error, Some("Enter at least 6 digits."));
        assert!(rt.program.unlock.note.is_none());
        assert_eq!(rt.program.workflows.security_prefs.pin_attempts, 0);
    }
    enter_pin(&mut rt, "246810");
    lock_again(&mut rt);
    assert_eq!(asked_for(&rt), ("unlock-pin", true));
}

#[test]
fn a_lock_during_a_key_change_asks_for_the_master_password() {
    use store::MutationKind::*;
    for (kind, first) in [
        (Key, "master-password"),
        (Pin, "master-password"),
        (Service(1, "Synced."), "master-password"),
        (Favourite, "unlock-pin"),
    ] {
        for by_screen in [false, true] {
            let (mut rt, mut host, _state) = locked_with_pin(true);
            enter_pin(&mut rt, "246810");
            assert_eq!(rt.program.page, Some(Page::Vault));
            rt.program.store.pretend_changing(kind);
            if by_screen {
                host.notify(HostState::Blocked);
                rt.advance(Duration::ZERO);
                host.notify(HostState::Active);
            } else {
                rt.sender().send(Msg::Lock).unwrap();
            }
            pump_worker(&mut rt);
            assert!(rt.program.page.is_none());
            assert_eq!(asked_for(&rt).0, first);
            if first == "unlock-pin" {
                click(&mut rt, "unlock-method-password");
            }
            assert!(input::node(&rt, "unlock-method-pin").is_some());
            type_secret(&mut rt, "master-password", "correct-horse-master-pass");
            click(&mut rt, "unlock-vault");
            pump_worker(&mut rt);
            lock_again(&mut rt);
            assert_eq!(asked_for(&rt), ("unlock-pin", true));
        }
    }
}

#[test]
fn too_many_wrong_pins_still_end_at_the_master_password() {
    let (mut rt, _host, _state) = locked_with_pin(true);
    for _ in 0..MAX_PIN_ATTEMPTS {
        enter_pin(&mut rt, "000000");
    }
    assert_eq!(asked_for(&rt), ("master-password", true));
    rt.sender().send(Msg::Lock).unwrap();
    pump_worker(&mut rt);
    assert_eq!(asked_for(&rt).0, "master-password");
}
