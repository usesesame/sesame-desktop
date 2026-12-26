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
