use crate::application::sync::coordinator_view;
use crate::sync::failure::*;
use serde_json::json;
use sesame_core::loader::LoadFailure;
use sesame_sync::canonical::{ProofError, MAX_CIPHERTEXT_BYTES};
use sesame_sync::capabilities::CapabilityError;
use sesame_sync::coordinator::Coordinator;
use sesame_sync::coordinator::{Halt, Outcome, Trouble};
use sesame_sync::floor::FloorRefusal;
use sesame_sync::server_trust::ServerFailure;
use sesame_sync::wire::SyncError;

const MARKER: &str = "FICTIONAL-SERVER-MARKER-7Q";

fn every_service_kind() -> Vec<SyncError> {
    vec![
        SyncError::SyncOff { hosted: true },
        SyncError::SyncOff { hosted: false },
        SyncError::Conflict,
        SyncError::NotApproved,
        SyncError::NotActivated,
        SyncError::NotEntitled,
        SyncError::PaymentDue,
        SyncError::NotFound,
        SyncError::StorageFull,
        SyncError::ServerFull { hosted: true },
        SyncError::ServerFull { hosted: false },
        SyncError::AccountSuspended { hosted: true },
        SyncError::AccountSuspended { hosted: false },
        SyncError::TooLarge,
        SyncError::Busy {
            retry_after_secs: 5,
        },
        SyncError::RateLimited {
            retry_after_secs: 45,
        },
        SyncError::LinkEnded,
        SyncError::Unreachable,
        SyncError::CertificateUntrusted,
        SyncError::ServerError,
        SyncError::Unrecognized,
        SyncError::SignatureRefused,
        SyncError::Replayed,
        SyncError::Rejected,
        SyncError::ServerNeedsUpdate,
        SyncError::Failed("Sesame could not gather randomness.".into()),
    ]
}

#[test]
fn every_service_kind_has_one_outcome() {
    let expected = [
        Outcome::Halt(Halt::SyncOff { hosted: true }),
        Outcome::Halt(Halt::SyncOff { hosted: false }),
        Outcome::Halt(Halt::Conflict { server_revision: 0 }),
        Outcome::Halt(Halt::Revoked),
        Outcome::Halt(Halt::NeedsNewKey),
        Outcome::Halt(Halt::NotEntitled),
        Outcome::Halt(Halt::PaymentDue),
        Outcome::Transient(Trouble::Unrecognized),
        Outcome::Halt(Halt::StorageFull),
        Outcome::Halt(Halt::ServerFull { hosted: true }),
        Outcome::Halt(Halt::ServerFull { hosted: false }),
        Outcome::Halt(Halt::AccountSuspended { hosted: true }),
        Outcome::Halt(Halt::AccountSuspended { hosted: false }),
        Outcome::Halt(Halt::TooLarge {
            vault_bytes: 0,
            limit_bytes: MAX_CIPHERTEXT_BYTES,
        }),
        Outcome::Busy {
            retry_after_secs: 5,
        },
        Outcome::Busy {
            retry_after_secs: 45,
        },
        Outcome::Halt(Halt::LinkEnded),
        Outcome::Transient(Trouble::Unreachable),
        Outcome::Transient(Trouble::CertificateUntrusted),
        Outcome::Transient(Trouble::ServerError),
        Outcome::Transient(Trouble::Unrecognized),
        Outcome::Transient(Trouble::Clock),
        Outcome::Transient(Trouble::ServerError),
        Outcome::Transient(Trouble::Unrecognized),
        Outcome::Transient(Trouble::Unrecognized),
        Outcome::Transient(Trouble::Local),
    ];
    let kinds = every_service_kind();
    assert_eq!(kinds.len(), expected.len());
    for (kind, outcome) in kinds.into_iter().zip(expected) {
        assert_eq!(
            SyncFailure::Service(kind.clone()).outcome(),
            outcome,
            "{kind:?}"
        );
    }
}

#[test]
fn only_a_missing_http_answer_is_retried_as_unreachable_on_any_path() {
    for failure in [
        ServerFailure::ServerError,
        ServerFailure::Unrecognized,
        ServerFailure::Invalid("x".into()),
        ServerFailure::LinkMismatch,
    ] {
        assert_ne!(
            SyncFailure::from_server(failure).outcome(),
            Outcome::Transient(Trouble::Unreachable)
        );
    }
    assert_eq!(
        SyncFailure::from_server(ServerFailure::Unreachable).outcome(),
        Outcome::Transient(Trouble::Unreachable)
    );
    for kind in every_service_kind() {
        let unreachable = SyncFailure::Service(kind.clone()).outcome()
            == Outcome::Transient(Trouble::Unreachable);
        assert_eq!(unreachable, kind == SyncError::Unreachable, "{kind:?}");
    }
    for status in [200, 400, 403, 418, 423, 500, 502, 507] {
        let error = sesame_sync::wire::classify(status, None, b"{}", true);
        assert_ne!(
            SyncFailure::Service(error).outcome(),
            Outcome::Transient(Trouble::Unreachable),
            "{status}"
        );
    }
}

#[test]
fn a_stop_the_desktop_decided_keeps_its_kind_and_its_own_words_for_a_button_press() {
    let cases = [
        (
            SyncFailure::locked(),
            Outcome::Halt(Halt::Locked),
            LOCKED.to_string(),
        ),
        (
            SyncFailure::not_approved(),
            Outcome::Halt(Halt::Revoked),
            NOT_APPROVED.to_string(),
        ),
        (
            SyncFailure::not_activated(),
            Outcome::Halt(Halt::NeedsNewKey),
            NOT_ACTIVATED.to_string(),
        ),
        (
            SyncFailure::newer_vault(),
            Outcome::Halt(Halt::NewerVault),
            NEWER_VAULT.to_string(),
        ),
        (
            SyncFailure::conflict(7),
            Outcome::Halt(Halt::Conflict { server_revision: 7 }),
            "sync_conflict:7".to_string(),
        ),
        (
            SyncFailure::too_large(12, 10),
            Outcome::Halt(Halt::TooLarge {
                vault_bytes: 12,
                limit_bytes: 10,
            }),
            too_large_message(12, 10),
        ),
        (
            SyncFailure::Fork("The device list was rewritten.".into()),
            Outcome::Halt(Halt::Fork),
            "sync_fork:The device list was rewritten.".to_string(),
        ),
        (
            SyncFailure::from_floor(FloorRefusal::TooOld),
            Outcome::Halt(Halt::Incompatible),
            sesame_sync::floor::REFUSAL.to_string(),
        ),
        (
            SyncFailure::from_floor(FloorRefusal::Damaged),
            Outcome::Halt(Halt::FloorDamaged),
            sesame_sync::floor::DAMAGED_REFUSAL.to_string(),
        ),
        (
            SyncFailure::from_capability(CapabilityError::DesktopTooOld, true),
            Outcome::Halt(Halt::Incompatible),
            sesame_sync::capabilities::DESKTOP_TOO_OLD.to_string(),
        ),
        (
            SyncFailure::from_server(ServerFailure::KeyChanged),
            Outcome::Halt(Halt::ServerKeyChanged),
            SERVER_KEY_CHANGED.to_string(),
        ),
    ];
    for (failure, outcome, text) in cases {
        assert_eq!(failure.outcome(), outcome, "{failure:?}");
        assert_eq!(String::from(failure), text);
    }
}

#[test]
fn a_refusal_in_the_signed_document_or_the_server_check_is_never_called_unreachable() {
    assert_eq!(
        SyncFailure::from_capability(CapabilityError::SyncOff, true).outcome(),
        Outcome::Halt(Halt::SyncOff { hosted: true })
    );
    assert_eq!(
        SyncFailure::from_capability(CapabilityError::SyncOff, false).outcome(),
        Outcome::Halt(Halt::SyncOff { hosted: false })
    );
    for (error, trouble) in [
        (CapabilityError::Unreachable, Trouble::Unreachable),
        (
            CapabilityError::CertificateUntrusted,
            Trouble::CertificateUntrusted,
        ),
        (CapabilityError::ClockDifference, Trouble::ServerClock),
        (
            CapabilityError::Refused { status: 502 },
            Trouble::ServerError,
        ),
        (
            CapabilityError::Refused { status: 404 },
            Trouble::Unrecognized,
        ),
        (CapabilityError::Untrusted, Trouble::ServerIdentity),
        (
            CapabilityError::Refused { status: 503 },
            Trouble::ServerError,
        ),
    ] {
        assert_eq!(
            SyncFailure::from_capability(error, true).outcome(),
            Outcome::Transient(trouble)
        );
    }
    for (failure, outcome) in [
        (
            ServerFailure::Unreachable,
            Outcome::Transient(Trouble::Unreachable),
        ),
        (
            ServerFailure::CertificateUntrusted,
            Outcome::Transient(Trouble::CertificateUntrusted),
        ),
        (
            ServerFailure::Invalid("x".into()),
            Outcome::Transient(Trouble::ServerIdentity),
        ),
        (
            ServerFailure::LinkMismatch,
            Outcome::Transient(Trouble::ServerIdentity),
        ),
        (
            ServerFailure::ClockDifference("x".into()),
            Outcome::Transient(Trouble::ServerClock),
        ),
        (
            ServerFailure::Incompatible("x".into()),
            Outcome::Halt(Halt::Incompatible),
        ),
        (
            ServerFailure::ServerOutdated("x".into()),
            Outcome::Halt(Halt::ServerOutdated { hosted: false }),
        ),
        (
            ServerFailure::ServerError,
            Outcome::Transient(Trouble::ServerError),
        ),
        (
            ServerFailure::Unrecognized,
            Outcome::Transient(Trouble::Unrecognized),
        ),
        (
            ServerFailure::RateLimited {
                retry_after_secs: 40,
            },
            Outcome::Busy {
                retry_after_secs: 40,
            },
        ),
    ] {
        assert_eq!(SyncFailure::from_server(failure).outcome(), outcome);
    }
}

#[test]
fn an_http_answer_from_the_signed_document_or_the_server_check_is_never_unreachable() {
    assert_eq!(
        SyncFailure::from_capability(CapabilityError::Refused { status: 429 }, true).outcome(),
        Outcome::Busy {
            retry_after_secs: sesame_sync::wire::RATE_LIMITED_DEFAULT_SECS,
        }
    );
    for failure in [
        ServerFailure::ServerError,
        ServerFailure::Unrecognized,
        ServerFailure::RateLimited {
            retry_after_secs: 5,
        },
        ServerFailure::Invalid("x".into()),
    ] {
        assert_ne!(
            SyncFailure::from_server(failure.clone()).outcome(),
            Outcome::Transient(Trouble::Unreachable),
            "{failure:?}"
        );
        assert!(!failure.message().contains("connection"), "{failure:?}");
    }
    for status in [400, 404, 429, 500, 502, 503] {
        assert_ne!(
            SyncFailure::from_capability(CapabilityError::Refused { status }, true).outcome(),
            Outcome::Transient(Trouble::Unreachable),
            "{status}"
        );
    }
}

#[test]
fn a_server_that_is_too_old_says_the_server_needs_the_update() {
    let hosted = halt_reason(&Halt::ServerOutdated { hosted: true }).expect("reason");
    let custom = halt_reason(&Halt::ServerOutdated { hosted: false }).expect("reason");
    assert!(
        hosted.contains("Sesame needs to update the Sync service"),
        "{hosted}"
    );
    assert!(!hosted.contains("whoever runs"), "{hosted}");
    assert!(
        custom.contains("If you run the server, update it"),
        "{custom}"
    );
    assert!(!custom.contains("Update Sesame"), "{custom}");
}

#[test]
fn a_server_this_device_cannot_confirm_is_named_as_such_and_never_blamed_on_an_old_app() {
    let text = trouble_reason(Trouble::ServerIdentity);
    assert!(text.contains("could not confirm"), "{text}");
    assert!(text.contains("sent nothing"), "{text}");
    assert!(!text.contains("update"), "{text}");
    let clock = trouble_reason(Trouble::ServerClock);
    assert_eq!(clock, "This computer's clock and the Sync server's clock disagree, so Sesame could not check the server. Check the date and time on this computer.");
    assert_ne!(clock, trouble_reason(Trouble::Clock));
}

#[test]
fn a_malformed_proof_from_the_server_is_an_answer_sesame_does_not_understand() {
    let proof = ProofError::invalid("The receipt is not valid.");
    let failure = SyncFailure::from_proof(proof.clone());
    assert_eq!(failure.outcome(), Outcome::Transient(Trouble::Unrecognized));
    assert_eq!(String::from(failure), proof.to_string());
}

#[test]
fn a_missing_link_on_this_device_says_it_is_not_linked() {
    assert_eq!(
        halt_reason(&Halt::NotLinked).expect("reason"),
        crate::network::account_service::NOT_LINKED
    );
    assert_ne!(halt_reason(&Halt::NotLinked), halt_reason(&Halt::LinkEnded));
}

#[test]
fn no_decision_depends_on_the_words_of_a_message() {
    for text in [
        sesame_sync::floor::REFUSAL,
        sesame_sync::floor::DAMAGED_REFUSAL,
        sesame_sync::wire::LINK_ENDED,
        NOT_ACTIVATED,
        NEWER_VAULT,
        LOCKED,
        "sync_conflict:7",
        "sync_fork:The device list was rewritten.",
        "sync_busy:5:Sesame Sync is busy.",
        "sync_too_large:12:10:x",
        "sync_not_entitled:x",
        "sync_locked",
        "This device is not approved to sync.",
        "Update Sesame before using Sync.",
        "This vault requires a newer version of Sesame.",
    ] {
        assert_eq!(
            SyncFailure::Local(text.into()).outcome(),
            Outcome::Transient(Trouble::Local),
            "{text}"
        );
        assert_eq!(
            SyncFailure::Service(SyncError::Failed(text.into())).outcome(),
            Outcome::Transient(Trouble::Local),
            "{text}"
        );
    }
    let same_words = "The same fictional words.";
    assert_ne!(
        SyncFailure::stopped(Halt::NewerVault, same_words).outcome(),
        SyncFailure::Retry {
            trouble: Trouble::Unrecognized,
            message: same_words.into(),
        }
        .outcome()
    );
}

#[test]
fn an_authenticated_snapshot_this_build_cannot_read_is_a_newer_vault_and_nothing_else_is() {
    for failure in [
        LoadFailure::RecoveryRequired { format: 11 },
        LoadFailure::NewerFormat { format: 12 },
    ] {
        assert_eq!(
            SyncFailure::from_snapshot(failure).outcome(),
            Outcome::Halt(Halt::NewerVault)
        );
    }
    for failure in [
        LoadFailure::Authentication,
        LoadFailure::InvalidStructure,
        LoadFailure::SizeLimit,
        LoadFailure::UnsupportedFormat { format: 2 },
    ] {
        assert_eq!(
            SyncFailure::from_snapshot(failure).outcome(),
            Outcome::Transient(Trouble::Local)
        );
    }
}

#[derive(Debug)]
struct Wrapped(Box<dyn std::error::Error + Send + Sync>);

impl std::fmt::Display for Wrapped {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "fictional connect error")
    }
}

impl std::error::Error for Wrapped {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.0.as_ref())
    }
}

#[test]
fn a_certificate_failure_deep_in_the_connection_error_is_named_as_one() {
    let certificate = Wrapped(Box::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer),
    )));
    assert_eq!(
        transport_failure(&Wrapped(Box::new(certificate))),
        SyncError::CertificateUntrusted
    );
    let expired = Wrapped(Box::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        rustls::Error::InvalidCertificate(rustls::CertificateError::Expired),
    )));
    assert_eq!(transport_failure(&expired), SyncError::CertificateUntrusted);
    let refused = Wrapped(Box::new(std::io::Error::from(
        std::io::ErrorKind::ConnectionRefused,
    )));
    assert_eq!(transport_failure(&refused), SyncError::Unreachable);
    let alert = Wrapped(Box::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        rustls::Error::DecryptError,
    )));
    assert_eq!(transport_failure(&alert), SyncError::Unreachable);
}

#[test]
fn every_new_stop_and_retry_has_its_own_plain_words() {
    let halts = [
        Halt::LinkEnded,
        Halt::SyncOff { hosted: true },
        Halt::SyncOff { hosted: false },
        Halt::AccountSuspended { hosted: true },
        Halt::AccountSuspended { hosted: false },
        Halt::StorageFull,
        Halt::ServerFull { hosted: true },
        Halt::ServerFull { hosted: false },
        Halt::NewerVault,
        Halt::ServerKeyChanged,
        Halt::ServerOutdated { hosted: true },
        Halt::ServerOutdated { hosted: false },
        Halt::NotLinked,
    ];
    let troubles = [
        Trouble::Unreachable,
        Trouble::CertificateUntrusted,
        Trouble::ServerError,
        Trouble::Unrecognized,
        Trouble::Clock,
        Trouble::ServerClock,
        Trouble::ServerIdentity,
        Trouble::Local,
    ];
    let mut texts: Vec<String> = halts
        .iter()
        .map(|halt| halt_reason(halt).expect("a reason"))
        .collect();
    texts.extend(troubles.into_iter().map(trouble_reason));
    for text in &texts {
        assert!(!text.is_empty());
        assert!(
            !text.contains(['\u{2014}', '\u{2013}', '(', ')', '\u{201c}', '\u{201d}']),
            "{text}"
        );
        assert!(text.ends_with('.'), "{text}");
    }
    let unique: std::collections::BTreeSet<&String> = texts.iter().collect();
    assert_eq!(unique.len(), texts.len());
    assert!(trouble_reason(Trouble::CertificateUntrusted).contains("certificate"));
    assert!(!trouble_reason(Trouble::Unrecognized).contains("reach"));
    let newer = halt_reason(&Halt::NewerVault).expect("reason");
    assert!(newer.contains("newer version of Sesame"));
    assert!(newer.ends_with("Your vault on this device was not changed."));
    for hosted in [true, false] {
        let full = halt_reason(&Halt::ServerFull { hosted }).expect("reason");
        assert!(full.contains("cannot store new data"), "{full}");
        assert!(!full.contains("save its changes"), "{full}");
    }
}

fn view_after(failure: SyncFailure) -> serde_json::Value {
    let coordinator = Coordinator::new();
    assert!(coordinator.begin());
    coordinator.finish(failure.outcome());
    serde_json::to_value(coordinator_view(&coordinator.status())).expect("view")
}

#[test]
fn server_text_never_reaches_what_the_window_is_given() {
    let codes = [
        "sync_invalid",
        "sync_signature_invalid",
        "not_authenticated",
        "sync_forbidden",
        "sync_not_activated",
        "sync_unavailable",
        "sync_not_entitled",
        "sync_vault_not_found",
        "sync_not_found",
        "sync_conflict",
        "sync_replayed",
        "sync_vault_exists",
        "sync_storage_limit_reached",
        "sync_too_large",
        "sync_server_full",
        "account_suspended",
        "too_many_attempts",
        MARKER,
    ];
    for hosted in [true, false] {
        for status in [
            200, 400, 401, 402, 403, 404, 409, 413, 418, 423, 429, 500, 503, 507,
        ] {
            for code in codes {
                let body = serde_json::to_vec(&json!({
                    "error": {"code": code, "message": MARKER}
                }))
                .expect("body");
                let error = sesame_sync::wire::classify(status, Some(MARKER), &body, hosted);
                let failure = SyncFailure::Service(error);
                let view = view_after(failure.clone()).to_string();
                assert!(!view.contains(MARKER), "{status} {code}");
                assert!(!String::from(failure).contains(MARKER), "{status} {code}");
            }
        }
    }
}

#[test]
fn the_window_is_told_the_kind_and_the_desktop_words_for_each_stop() {
    let view = view_after(SyncFailure::Service(SyncError::AccountSuspended {
        hosted: true,
    }));
    assert_eq!(view["phase"], "halted");
    assert_eq!(view["halt"], "account_suspended");
    assert_eq!(view["reason"], sesame_sync::wire::SUSPENDED_HOSTED);
    let view = view_after(SyncFailure::Service(SyncError::SyncOff { hosted: false }));
    assert_eq!(view["halt"], "sync_off");
    assert_eq!(view["reason"], sesame_sync::wire::SYNC_TURNED_OFF);
    let view = view_after(SyncFailure::Service(SyncError::Unrecognized));
    assert_eq!(view["phase"], "retrying");
    assert_eq!(view["trouble"], "unrecognized");
    assert_eq!(view["reason"], sesame_sync::wire::UNRECOGNIZED);
    let view = view_after(SyncFailure::newer_vault());
    assert_eq!(view["halt"], "newer_vault");
    assert_eq!(view["reason"], NEWER_VAULT);
    let view = view_after(SyncFailure::conflict(4));
    assert_eq!(view["halt"], "conflict");
    assert_eq!(view["reason"], "");
}

#[test]
fn a_payment_that_did_not_go_through_stops_sync_with_its_own_kind_and_words() {
    assert_eq!(
        SyncFailure::Service(SyncError::PaymentDue).outcome(),
        Outcome::Halt(Halt::PaymentDue)
    );
    assert!(Halt::PaymentDue.fixable_elsewhere());
    let view = view_after(SyncFailure::Service(SyncError::PaymentDue));
    assert_eq!(view["phase"], "halted");
    assert_eq!(view["halt"], "payment_due");
    assert_eq!(view["reason"], sesame_sync::wire::PAYMENT_DUE);
    assert_eq!(
        String::from(SyncFailure::Service(SyncError::PaymentDue)),
        sesame_sync::wire::PAYMENT_DUE
    );
}

#[test]
fn a_payment_due_while_joining_or_creating_has_its_own_true_words() {
    assert_eq!(
        present_for_join(SyncError::PaymentDue),
        sesame_sync::wire::PAYMENT_DUE_JOIN
    );
    assert_eq!(
        present_for_create(SyncError::PaymentDue),
        sesame_sync::wire::PAYMENT_DUE_CREATE
    );
    for text in [
        sesame_sync::wire::PAYMENT_DUE_JOIN,
        sesame_sync::wire::PAYMENT_DUE_CREATE,
    ] {
        assert!(text.contains("the last payment for your Sesame Sync plan did not go through"));
        assert!(text
            .contains("Update your payment method on the Sync plan page of your Sesame account"));
        assert!(!text.contains("download"));
    }
    assert_eq!(
        present_for_join(SyncError::Unreachable),
        present(SyncError::Unreachable)
    );
    assert_eq!(
        present_for_create(SyncError::Conflict),
        present(SyncError::Conflict)
    );
}

#[test]
fn a_vault_this_build_cannot_read_is_never_blamed_for_certain_on_a_newer_version() {
    for failure in [
        LoadFailure::RecoveryRequired { format: 11 },
        LoadFailure::NewerFormat { format: 12 },
    ] {
        let text = String::from(SyncFailure::from_snapshot(failure));
        assert_eq!(text, NEWER_VAULT);
    }
    assert!(NEWER_VAULT.contains("may have been saved with a newer version of Sesame"));
    assert!(!NEWER_VAULT.contains("saved this vault with a newer version"));
}
