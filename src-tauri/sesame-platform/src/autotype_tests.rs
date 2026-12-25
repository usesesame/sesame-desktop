use super::*;

const TERMINAL: ForegroundWindow = ForegroundWindow {
    window: 100,
    process_id: 4100,
};

#[derive(Default)]
struct Keys(String);

impl TypingTarget for Keys {
    fn foreground(&self) -> Option<ForegroundWindow> {
        Some(TERMINAL)
    }

    fn own_process_id(&self) -> u32 {
        4300
    }

    fn type_text(&mut self, text: &[char], reached: &mut bool) -> VaultResult<()> {
        self.0.extend(text);
        *reached = true;
        Ok(())
    }

    fn press_tab(&mut self) -> VaultResult<()> {
        self.0.push_str("<tab>");
        Ok(())
    }
}

fn type_login(username: &str, password: &str) -> (VaultResult<()>, String, Typed) {
    let mut keys = Keys::default();
    let mut typed = Typed::default();
    let result = type_tracked(&mut keys, username, password, &mut typed);
    (result, keys.0, typed)
}

#[test]
fn a_stored_control_character_stops_the_login_before_any_key_is_sent() {
    let hidden = (0..=0x1f)
        .chain(0x7f..=0x9f)
        .chain([0x2028, 0x2029])
        .filter_map(char::from_u32);
    for key in hidden {
        let password = format!("fictional-long-password{key}");
        let username = format!("{key}fictional-user");
        let middle = format!("fictional{key}command");
        for (username, password) in [
            ("fictional-user", password.as_str()),
            (username.as_str(), "fictional-password"),
            ("", middle.as_str()),
            (middle.as_str(), ""),
        ] {
            let (result, sent, typed) = type_login(username, password);
            assert_eq!(result, Err(HIDDEN_KEY_MESSAGE.to_string()), "{key:?}");
            assert_eq!(sent, "", "{key:?}");
            assert_eq!(typed, Typed::default(), "{key:?}");
        }
    }
}

#[test]
fn ordinary_passwords_keep_the_tab_sesame_adds() {
    for password in [
        "fictional password with spaces",
        " ~!@#$%^&*()_+`-=[]{}|;':\",./<>?\\ ",
        "\u{17e}\u{105}sis-\u{5bc6}\u{7801}-\u{1F511}-\u{a0}",
    ] {
        let (result, sent, typed) = type_login("fictional-user", password);
        assert_eq!(result, Ok(()));
        assert_eq!(sent, format!("fictional-user<tab>{password}"));
        assert!(typed.username && typed.password);
    }
}
