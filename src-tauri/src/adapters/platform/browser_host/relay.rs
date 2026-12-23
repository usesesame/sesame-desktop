fn serve<R: Read, W: Write>(mut input: R, mut output: W) -> io::Result<usize> {
    serve_with_relay(&mut input, &mut output, desktop_response)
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

fn desktop_response(request: &BrowserRequest) -> BrowserResponse {
    public_response(request, crate::browser_pipe::request)
}

fn public_response(
    request: &BrowserRequest,
    send: impl FnOnce(&[u8]) -> io::Result<Zeroizing<Vec<u8>>>,
) -> BrowserResponse {
    if !crate::browser_pairing::public(request) {
        return BrowserResponse::error_for(request, "Invalid browser request.");
    }
    let request_bytes = match request.to_zeroizing_bytes() {
        Ok(bytes) if !bytes.is_empty() && bytes.len() <= MAX_NATIVE_MESSAGE_BYTES => bytes,
        _ => return unavailable_without_desktop(request),
    };
    let response_bytes = match send(&request_bytes) {
        Ok(bytes) => bytes,
        Err(_) => return unavailable_without_desktop(request),
    };
    match serde_json::from_slice::<BrowserResponse>(&response_bytes) {
        Ok(response) if response.validate_for(request) => response,
        _ => unavailable_without_desktop(request),
    }
}

fn unavailable_without_desktop(request: &BrowserRequest) -> BrowserResponse {
    match request.message_type.as_str() {
        "capabilities" => BrowserResponse::capabilities_for(request, false, None),
        "activate" => BrowserResponse::activated(&request.request_id, launch_desktop_app()),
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
