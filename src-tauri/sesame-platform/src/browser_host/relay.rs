use std::io::{self, ErrorKind, Read, Write};

use zeroize::Zeroizing;

use crate::browser_protocol::{
    supported_protocol_version, BrowserRequest, BrowserResponse, MAX_NATIVE_MESSAGE_BYTES,
};

pub fn serve<R: Read, W: Write>(
    mut input: R,
    mut output: W,
    launch_desktop: fn() -> bool,
) -> io::Result<usize> {
    serve_with_relay(&mut input, &mut output, |request| {
        public_response(request, crate::browser_pipe::request, launch_desktop)
    })
}

fn serve_with_relay<R, W, F>(input: &mut R, output: &mut W, mut relay: F) -> io::Result<usize>
where
    R: Read,
    W: Write,
    F: FnMut(&BrowserRequest) -> BrowserResponse,
{
    let mut response_count = 0;
    loop {
        let mut size_bytes = [0_u8; 4];
        match input.read_exact(&mut size_bytes) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(response_count),
            Err(error) => return Err(error),
        }
        let size = u32::from_le_bytes(size_bytes) as usize;
        if size == 0 || size > crate::browser_pipe::MAX_PIPE_MESSAGE_BYTES {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "invalid native message size",
            ));
        }
        let mut payload = Zeroizing::new(vec![0_u8; size]);
        input.read_exact(&mut payload)?;
        if crate::browser_pairing::is_frame(&payload) {
            let bytes = crate::browser_pipe::request(&payload)
                .unwrap_or_else(|_| Zeroizing::new(crate::browser_pairing::offline()));
            if !crate::browser_pairing::valid_reply(&bytes) {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "invalid paired response",
                ));
            }
            output.write_all(&(bytes.len() as u32).to_le_bytes())?;
            output.write_all(&bytes)?;
            output.flush()?;
            response_count += 1;
            continue;
        }
        if size > MAX_NATIVE_MESSAGE_BYTES {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "invalid native message size",
            ));
        }
        let request = match serde_json::from_slice::<BrowserRequest>(&payload) {
            Ok(request) => request,
            Err(_) => {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "invalid native message",
                ));
            }
        };
        if !supported_protocol_version(&request.message_type, request.version) {
            write_message(
                output,
                &BrowserResponse::error_for(&request, "Unsupported protocol version."),
            )?;
            response_count += 1;
            continue;
        }
        if !request.validate() {
            write_message(
                output,
                &BrowserResponse::error_for(&request, "Invalid browser request."),
            )?;
            response_count += 1;
            continue;
        }

        // This process never opens a vault or derives a key; it relays the broker's closed schema.
        let response = relay(&request);
        if !response.validate_for(&request) {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "invalid desktop broker response",
            ));
        }
        write_message(output, &response)?;
        response_count += 1;
    }
}

fn public_response(
    request: &BrowserRequest,
    send: impl FnOnce(&[u8]) -> io::Result<Zeroizing<Vec<u8>>>,
    launch_desktop: fn() -> bool,
) -> BrowserResponse {
    if !crate::browser_pairing::public(request) {
        return BrowserResponse::error_for(request, "Invalid browser request.");
    }
    let request_bytes = match request.to_zeroizing_bytes() {
        Ok(bytes) if !bytes.is_empty() && bytes.len() <= MAX_NATIVE_MESSAGE_BYTES => bytes,
        _ => return unavailable_without_desktop(request, launch_desktop),
    };
    let response_bytes = match send(&request_bytes) {
        Ok(bytes) => bytes,
        Err(_) => return unavailable_without_desktop(request, launch_desktop),
    };
    match serde_json::from_slice::<BrowserResponse>(&response_bytes) {
        Ok(response) if response.validate_for(request) => response,
        _ => unavailable_without_desktop(request, launch_desktop),
    }
}

fn unavailable_without_desktop(
    request: &BrowserRequest,
    launch_desktop: fn() -> bool,
) -> BrowserResponse {
    match request.message_type.as_str() {
        "capabilities" => BrowserResponse::capabilities_for(request, false, None),
        "activate" => BrowserResponse::activated(&request.request_id, launch_desktop()),
        "identity" => {
            BrowserResponse::identity_unavailable(&request.request_id, "desktopUnavailable")
        }
        "save" => BrowserResponse::save_unavailable(&request.request_id, "desktopUnavailable"),
        "card" => BrowserResponse::card_unavailable(&request.request_id, "desktopUnavailable"),
        "totp" => BrowserResponse::totp_unavailable(&request.request_id, "desktopUnavailable"),
        "change" | "create" | "pending" => {
            BrowserResponse::operation_unavailable(request, "desktopUnavailable")
        }
        _ => BrowserResponse::unavailable(request, "desktopUnavailable"),
    }
}

fn write_message<W: Write>(output: &mut W, response: &BrowserResponse) -> io::Result<()> {
    let bytes = response.to_zeroizing_bytes().map_err(|_| {
        io::Error::new(
            ErrorKind::InvalidData,
            "native response could not be encoded",
        )
    })?;
    if bytes.is_empty() || bytes.len() > MAX_NATIVE_MESSAGE_BYTES {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "native response too large",
        ));
    }
    output.write_all(&(bytes.len() as u32).to_le_bytes())?;
    output.write_all(&bytes)?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(message_type: &str) -> BrowserRequest {
        let version = match message_type {
            "fill" => crate::browser_protocol::LOOKALIKE_PROTOCOL_VERSION,
            "card" => crate::browser_protocol::CARD_PROTOCOL_VERSION,
            "totp" => crate::browser_protocol::TOTP_PROTOCOL_VERSION,
            "change" | "create" | "pending" => {
                crate::browser_protocol::PENDING_PASSWORD_PROTOCOL_VERSION
            }
            _ => crate::browser_protocol::PROTOCOL_VERSION,
        };
        let generates = matches!(message_type, "change" | "create");
        BrowserRequest {
            version,
            message_type: message_type.to_string(),
            request_id: "request-1".to_string(),
            origin: Some("https://example.test".to_string()),
            fields: if message_type == "identity" {
                Some("email".to_string())
            } else if message_type == "card" {
                Some("number".to_string())
            } else {
                None
            },
            username: None,
            password: (message_type == "save").then(|| "fictional-password".to_string()),
            title: None,
            kind: (message_type == "save").then(|| "new".to_string()),
            style: generates.then(|| "characters".to_string()),
            size: generates.then_some(20),
            handle: (message_type == "pending")
                .then(|| "fictional-handle-for-examples-only-AAAAAAAA".to_string()),
            action: (message_type == "pending").then(|| "filled".to_string()),
            passkey: None,
        }
    }

    #[test]
    fn unavailable_fallbacks_carry_the_request_type() {
        for (message_type, expected) in [
            ("identity", "identity-unavailable"),
            ("save", "save-unavailable"),
            ("fill", "fill-unavailable"),
            ("card", "card-unavailable"),
            ("totp", "totp-unavailable"),
            ("change", "change-unavailable"),
            ("create", "create-unavailable"),
            ("pending", "pending-unavailable"),
        ] {
            let request = request(message_type);
            assert!(request.validate(), "{message_type} request validates");
            let response = unavailable_without_desktop(&request, || false);
            assert_eq!(response.message_type, expected);
            assert!(
                response.validate_for(&request),
                "{expected} binds to its request"
            );
        }
    }

    fn frame(payload: &[u8]) -> Vec<u8> {
        let mut framed = (payload.len() as u32).to_le_bytes().to_vec();
        framed.extend_from_slice(payload);
        framed
    }

    fn decode_frame(bytes: &[u8]) -> BrowserResponse {
        let size = u32::from_le_bytes(bytes[..4].try_into().expect("a frame size")) as usize;
        serde_json::from_slice(&bytes[4..4 + size]).expect("a framed response")
    }

    fn v3_fill_request() -> BrowserRequest {
        BrowserRequest {
            version: crate::browser_protocol::FILL_MATCH_PROTOCOL_VERSION,
            message_type: "fill".to_string(),
            request_id: "fill-3-1".to_string(),
            origin: Some("https://example.test".to_string()),
            fields: None,
            username: None,
            password: None,
            title: None,
            kind: None,
            style: None,
            size: None,
            handle: None,
            action: None,
            passkey: None,
        }
    }

    #[test]
    fn a_legacy_save_never_reaches_the_pipe() {
        let request = crate::browser_pairing::parse_pipe_request(br#"{"version":1,"type":"save","requestId":"fictional-save","kind":"new","origin":"https://example.test","password":"fictional-secret"}"#).unwrap();
        let response = public_response(
            &request,
            |_| panic!("plaintext save reached the pipe"),
            || false,
        );
        assert!(response.validate_for(&request));
        assert_eq!(response.message_type, "error");
    }

    #[test]
    fn a_version_three_fill_is_refused_by_the_host_relay() {
        let request = v3_fill_request();
        let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();
        let mut output = Vec::new();
        let response_count =
            serve_with_relay(&mut input.as_slice(), &mut output, |_| unreachable!())
                .expect("the host answers an unsupported version");

        assert_eq!(response_count, 1);
        let response = decode_frame(&output);
        assert_eq!(
            response.version,
            crate::browser_protocol::FILL_MATCH_PROTOCOL_VERSION
        );
        assert_eq!(response.message_type, "error");
        assert_eq!(
            response.message.as_deref(),
            Some("Unsupported protocol version.")
        );
    }

    fn v4_totp_request() -> BrowserRequest {
        BrowserRequest {
            version: crate::browser_protocol::TOTP_PROTOCOL_VERSION,
            message_type: "totp".to_string(),
            request_id: "totp-4-1".to_string(),
            origin: Some("https://example.test".to_string()),
            fields: None,
            username: None,
            password: None,
            title: None,
            kind: None,
            style: None,
            size: None,
            handle: None,
            action: None,
            passkey: None,
        }
    }

    #[test]
    fn a_version_four_totp_survives_the_host_relay() {
        let request = v4_totp_request();
        let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();
        let mut output = Vec::new();
        let response_count = serve_with_relay(&mut input.as_slice(), &mut output, |request| {
            BrowserResponse::totp_for(request, "287082".to_string(), 18)
        })
        .expect("the relay serves the request");

        assert_eq!(response_count, 1);
        let response = decode_frame(&output);
        assert_eq!(
            response.version,
            crate::browser_protocol::TOTP_PROTOCOL_VERSION
        );
        assert_eq!(response.message_type, "totp");
        assert_eq!(response.code.as_deref(), Some("287082"));
        assert_eq!(response.remaining_seconds, Some(18));
    }

    #[test]
    fn the_desktop_unavailable_fallback_binds_version_four() {
        let request = v4_totp_request();
        assert!(request.validate());
        let response = unavailable_without_desktop(&request, || false);
        assert_eq!(response.message_type, "totp-unavailable");
        assert_eq!(response.reason.as_deref(), Some("desktopUnavailable"));
        assert_eq!(
            response.version,
            crate::browser_protocol::TOTP_PROTOCOL_VERSION
        );
        assert!(response.validate_for(&request));
    }

    fn v5_fill_request() -> BrowserRequest {
        BrowserRequest {
            version: crate::browser_protocol::LOOKALIKE_PROTOCOL_VERSION,
            message_type: "fill".to_string(),
            request_id: "fill-5-1".to_string(),
            origin: Some("https://example.test".to_string()),
            fields: None,
            username: None,
            password: None,
            title: None,
            kind: None,
            style: None,
            size: None,
            handle: None,
            action: None,
            passkey: None,
        }
    }

    #[test]
    fn a_version_five_fill_survives_the_host_relay() {
        let request = v5_fill_request();
        let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();
        let mut output = Vec::new();
        let response_count = serve_with_relay(&mut input.as_slice(), &mut output, |request| {
            BrowserResponse::lookalike_unavailable(request, "apple.com".to_string())
        })
        .expect("the relay serves the request");

        assert_eq!(response_count, 1);
        let response = decode_frame(&output);
        assert_eq!(
            response.version,
            crate::browser_protocol::LOOKALIKE_PROTOCOL_VERSION
        );
        assert_eq!(response.message_type, "fill-unavailable");
        assert_eq!(response.reason.as_deref(), Some("lookalike"));
        assert_eq!(response.lookalike.as_deref(), Some("apple.com"));
    }

    #[test]
    fn the_desktop_unavailable_fallback_binds_version_five() {
        let request = v5_fill_request();
        assert!(request.validate());
        let response = unavailable_without_desktop(&request, || false);
        assert_eq!(response.message_type, "fill-unavailable");
        assert_eq!(response.reason.as_deref(), Some("desktopUnavailable"));
        assert_eq!(
            response.version,
            crate::browser_protocol::LOOKALIKE_PROTOCOL_VERSION
        );
        assert!(response.validate_for(&request));
    }

    #[test]
    fn a_version_five_request_that_is_not_fill_is_refused() {
        for message_type in ["totp", "identity", "card", "save", "capabilities"] {
            let mut request = v5_fill_request();
            request.message_type = message_type.to_string();
            assert!(
                !request.validate(),
                "version five accepted a {message_type} request"
            );
        }
    }

    fn v5_capabilities_request() -> BrowserRequest {
        BrowserRequest {
            version: crate::browser_protocol::LOOKALIKE_PROTOCOL_VERSION,
            message_type: "capabilities".to_string(),
            request_id: "capabilities-5-1".to_string(),
            origin: None,
            fields: None,
            username: None,
            password: None,
            title: None,
            kind: None,
            style: None,
            size: None,
            handle: None,
            action: None,
            passkey: None,
        }
    }

    #[test]
    fn a_version_five_capabilities_probe_is_refused_by_the_host_relay() {
        let request = v5_capabilities_request();
        let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();
        let mut output = Vec::new();
        let response_count =
            serve_with_relay(&mut input.as_slice(), &mut output, |_| unreachable!())
                .expect("the host answers an unsupported version");

        assert_eq!(response_count, 1);
        let response = decode_frame(&output);
        assert_eq!(
            response.version,
            crate::browser_protocol::LOOKALIKE_PROTOCOL_VERSION
        );
        assert_eq!(response.message_type, "error");
        assert_eq!(response.request_id, request.request_id);
        assert_eq!(
            response.message.as_deref(),
            Some("Unsupported protocol version.")
        );
        assert!(response.validate_for(&request));
    }

    #[test]
    fn a_change_create_or_pending_request_at_another_version_never_reaches_the_desktop() {
        for message_type in ["change", "create", "pending"] {
            let mut request = request(message_type);
            assert!(request.validate());
            request.version = crate::browser_protocol::SITE_MATCH_PROTOCOL_VERSION;
            let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();
            let mut output = Vec::new();
            let response_count =
                serve_with_relay(&mut input.as_slice(), &mut output, |_| unreachable!())
                    .expect("the host answers");
            assert_eq!(response_count, 1);
            let response = decode_frame(&output);
            assert_eq!(response.message_type, "error");
            assert_eq!(
                response.message.as_deref(),
                Some("Unsupported protocol version.")
            );
        }
    }

    fn relayed_change_answer(request: &BrowserRequest) -> BrowserResponse {
        BrowserResponse::changed(
            request,
            "fictional-current-value".to_string(),
            "fictional-new-value".to_string(),
            "fictional-handle-for-examples-only-AAAAAAAA".to_string(),
            "exact",
        )
    }

    #[test]
    fn a_relayed_change_answer_with_an_unexpected_secret_is_refused() {
        let request = request("change");
        let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();

        let mut output = Vec::new();
        serve_with_relay(&mut input.as_slice(), &mut output, relayed_change_answer)
            .expect("a well formed change answer is relayed");
        assert_eq!(decode_frame(&output).message_type, "changed");

        let mut output = Vec::new();
        let result = serve_with_relay(&mut input.as_slice(), &mut output, |request| {
            let mut response = relayed_change_answer(request);
            response.password = Some("fictional-example-value".to_string());
            response
        });
        assert!(result.is_err());
        assert!(output.is_empty());
    }

    #[test]
    fn a_relayed_pending_answer_with_an_unexpected_secret_is_refused() {
        let request = request("pending");
        let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();
        let mut output = Vec::new();
        let result = serve_with_relay(&mut input.as_slice(), &mut output, |request| {
            let mut response = BrowserResponse::pending_state(request, "confirmed");
            response.password = Some("fictional-example-value".to_string());
            response
        });
        assert!(result.is_err());
        assert!(output.is_empty());
    }

    #[test]
    fn a_totp_request_on_an_older_protocol_is_refused() {
        for version in [
            crate::browser_protocol::PROTOCOL_VERSION,
            crate::browser_protocol::CARD_PROTOCOL_VERSION,
            crate::browser_protocol::FILL_MATCH_PROTOCOL_VERSION,
        ] {
            let mut request = v4_totp_request();
            request.version = version;
            assert!(
                !request.validate(),
                "version {version} accepted a totp request"
            );
            let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();
            let mut output = Vec::new();
            let response_count =
                serve_with_relay(&mut input.as_slice(), &mut output, |_| unreachable!())
                    .expect("the host answers an invalid request");
            assert_eq!(response_count, 1);
            let response = decode_frame(&output);
            assert_eq!(response.message_type, "error");
            assert_eq!(
                response.message.as_deref(),
                Some("Unsupported protocol version.")
            );
        }
    }

    #[test]
    fn a_version_four_request_that_is_not_totp_is_refused() {
        for message_type in ["fill", "identity", "card", "save", "capabilities"] {
            let mut request = v4_totp_request();
            request.message_type = message_type.to_string();
            assert!(
                !request.validate(),
                "version four accepted a {message_type} request"
            );
        }
    }

    #[test]
    fn host_errors_are_bound_to_the_request_version() {
        let future = br#"{"version":9,"type":"fill","requestId":"fill-future-1","origin":"https://example.test"}"#;
        let input = frame(future);
        let mut output = Vec::new();
        let response_count =
            serve_with_relay(&mut input.as_slice(), &mut output, |_| unreachable!())
                .expect("the host answers an unsupported version");
        assert_eq!(response_count, 1);
        let response = decode_frame(&output);
        assert_eq!(response.version, 9);
        assert_eq!(response.message_type, "error");
        assert_eq!(
            response.message.as_deref(),
            Some("Unsupported protocol version.")
        );

        let invalid = br#"{"version":3,"type":"fill","requestId":"fill-3-invalid"}"#;
        let input = frame(invalid);
        let mut output = Vec::new();
        let response_count =
            serve_with_relay(&mut input.as_slice(), &mut output, |_| unreachable!())
                .expect("the host answers an unsupported version");
        assert_eq!(response_count, 1);
        let response = decode_frame(&output);
        assert_eq!(
            response.version,
            crate::browser_protocol::FILL_MATCH_PROTOCOL_VERSION
        );
        assert_eq!(
            response.message.as_deref(),
            Some("Unsupported protocol version.")
        );

        let malformed = br#"{"version":1,"type":"save","requestId":"save-1-invalid","origin":"https://example.test","kind":"new"}"#;
        let input = frame(malformed);
        let mut output = Vec::new();
        let response_count =
            serve_with_relay(&mut input.as_slice(), &mut output, |_| unreachable!())
                .expect("the host answers an invalid request");
        assert_eq!(response_count, 1);
        let response = decode_frame(&output);
        assert_eq!(response.version, crate::browser_protocol::PROTOCOL_VERSION);
        assert_eq!(
            response.message.as_deref(),
            Some("Invalid browser request.")
        );
    }

    #[test]
    fn malformed_frames_end_the_host_without_a_response() {
        let mut zero_size: &[u8] = &[0, 0, 0, 0];
        let mut output = Vec::new();
        let error = serve_with_relay(&mut zero_size, &mut output, |_| unreachable!())
            .expect_err("a zero size frame fails");
        assert_eq!(error.kind(), ErrorKind::InvalidData);

        let oversize = (crate::browser_pipe::MAX_PIPE_MESSAGE_BYTES as u32 + 1).to_le_bytes();
        let mut oversize_reader: &[u8] = &oversize;
        let mut output = Vec::new();
        let error = serve_with_relay(&mut oversize_reader, &mut output, |_| unreachable!())
            .expect_err("an oversize frame fails");
        assert_eq!(error.kind(), ErrorKind::InvalidData);

        let payload = b"{";
        let mut invalid: Vec<u8> = (payload.len() as u32).to_le_bytes().to_vec();
        invalid.extend_from_slice(payload);
        let mut invalid_reader: &[u8] = &invalid;
        let mut output = Vec::new();
        let error = serve_with_relay(&mut invalid_reader, &mut output, |_| unreachable!())
            .expect_err("invalid JSON fails");
        assert_eq!(error.kind(), ErrorKind::InvalidData);
    }
}
