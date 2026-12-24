// From idevice's tools (src/coredevice_stream.rs), MIT, Jackson Coxson:
// starts the CoreDevice screen stream the way Xcode's Device Hub does.
// Jackson Coxson
//
// Shared helper for bringing up a CoreDevice screen media stream over the
// displayservice. Used by `screencapture` (to receive the video) and by `hid`
// (to hold open dtuhidd's authentication gate while sending touch reports — the
// RTP payload is discarded there).

use idevice::{
    ReadWrite, RsdService,
    core_device::{
        CallInfoBlob, DisplayServiceClient, build_screen_audio_offer, build_screen_video_offer,
        build_start_audio_parameters, build_start_video_parameters,
    },
    rsd::RsdHandshake,
    tcp::handle::{AdapterHandle, UdpSocketHandle},
};

/// `clientSupportedFeatures` is what *we* (the controller) support, NOT the
/// device's mask. Device Hub sends 140 for screen sharing; sending the device's
/// larger mask makes the negotiator produce an invalid video config.
const CLIENT_SUPPORTED_FEATURES: u64 = 140;

/// An active screen media stream and the UDP sockets the device sends RTP to.
pub struct ScreenMediaStream {
    pub client: DisplayServiceClient<Box<dyn ReadWrite>>,
    /// Audio RTP receiver socket (kept bound for the lifetime of the stream).
    /// Unread, but held: the session is the audio leg plus the video.
    #[allow(dead_code)]
    pub audio_udp: UdpSocketHandle,
    /// Video RTP receiver socket — the HEVC stream.
    pub video_udp: UdpSocketHandle,
}

/// Before the phone's own words for not showing its screen.
pub const REFUSED: &str = "the phone refuses: ";

/// What the phone says of an error: an archived NSError within the answer,
/// of which the sentences are kept.
fn said(e: &str) -> Option<String> {
    let mut out: Vec<String> = vec![];
    for part in e.split("Data([").skip(1) {
        let bytes: Vec<u8> = part.split(']').next()?.split(',').map_while(|n| n.trim().parse().ok()).collect();
        let Ok(plist::Value::Dictionary(d)) = plist::from_bytes(&bytes) else { continue };
        for o in d.get("$objects").and_then(|o| o.as_array()).into_iter().flatten() {
            if let Some(s) = o.as_string().filter(|s| s.contains(' ')).map(str::trim) {
                if !out.iter().any(|o| o == s) {
                    out.push(s.into());
                }
            }
        }
    }
    (!out.is_empty()).then(|| out.join(" / "))
}

/// Connect the displayservice and start the audio+video screen-sharing session.
///
/// Mirrors what Device Hub does: an audio stream is started first to establish
/// the screen-sharing session, then video on the same `clientSessionID`. All
/// progress is logged to stderr. On error returns a human-readable message.
pub async fn start_screen_media_stream(
    adapter: &mut AdapterHandle,
    handshake: &mut RsdHandshake,
    display_id: i64,
) -> Result<ScreenMediaStream, String> {
    macro_rules! log {
        ($($arg:tt)*) => {{ eprintln!($($arg)*); }};
    }

    let mut client = DisplayServiceClient::connect_rsd(adapter, handshake)
        .await
        .map_err(|e| format!("no display service: {e:?}"))?;

    let audio_udp = adapter
        .bind_udp(0)
        .await
        .map_err(|e| format!("bind_udp(audio) failed: {e:?}"))?;
    let video_udp = adapter
        .bind_udp(0)
        .await
        .map_err(|e| format!("bind_udp(video) failed: {e:?}"))?;
    let receiver_ip = adapter.host_ip().to_string();
    let audio_receiver_port = audio_udp.local_port();
    let receiver_port = video_udp.local_port();
    // The device is the sender; the host (controller) assigns its endpoint too.
    let sender_ip = adapter.peer_ip().to_string();
    log!("video receiver = {receiver_ip}:{receiver_port}, sender = {sender_ip}");

    // VCCallInfoBlob describing this (host) endpoint. The string values mirror a
    // captured Device Hub offer the device accepted.
    let call_info = CallInfoBlob {
        call_id: 0,
        client_version: 1,
        device_type: "Mac17,7".into(),
        framework_version: "2205.3.1".into(),
        os_version: "25F71".into(),
        device_name: None,
        audio_device_uid: None,
    };

    // The screen-sharing session is keyed by clientSessionID; both the audio and
    // video streams share it.
    let client_session_id = uuid::Uuid::new_v4();

    // Device Hub starts an audio stream first; video stands on its own, and
    // nothing here plays the phone's sound, so the audio leg is opt-in
    // (DOTMIRROR_AUDIO=1) rather than holding the phone's audio for nothing.
    let with_audio = std::env::var("DOTMIRROR_AUDIO").map_or(false, |v| v == "1");
    let audio_call_id = uuid::Uuid::new_v4().to_string().to_uppercase();
    let audio_offer = build_screen_audio_offer(&audio_call_id, &call_info)
        .map_err(|e| format!("audio offer build failed: {e:?}"))?;
    let audio_params = build_start_audio_parameters(
        &receiver_ip,
        audio_receiver_port,
        &sender_ip,
        50000,
        audio_offer,
        CLIENT_SUPPORTED_FEATURES,
        client_session_id,
    );
    if with_audio {
        client
            .start_media_stream(audio_params)
            .await
            .map_err(|e| format!("audio startMediaStream failed: {e:?}"))?;
        log!("audio stream started (session {client_session_id})");
    }

    // Start the video stream on the same session.
    let call_id = uuid::Uuid::new_v4().to_string().to_uppercase();
    // SSRC declared in the offer (field 5.1); must match the RTCP sender SSRC if
    // sending feedback. This tool doesn't send RTCP, so any value works.
    let our_ssrc = uuid::Uuid::new_v4().as_u128() as u32;
    let offer = build_screen_video_offer(&call_id, &call_info, our_ssrc)
        .map_err(|e| format!("video offer build failed: {e:?}"))?;
    let params = build_start_video_parameters(
        &receiver_ip,
        receiver_port,
        &sender_ip,
        50001,
        offer,
        CLIENT_SUPPORTED_FEATURES,
        display_id,
        client_session_id,
    );
    let _answer = client
        .start_media_stream(params)
        .await
        .map_err(|e| {
            let e = format!("{e:?}");
            // (In the log as short as it is telling.)
            match said(&e) {
                Some(why) => format!("{REFUSED}{why}"),
                None => format!("video startMediaStream failed: {e}"),
            }
        })?;
    log!("video stream started (session {client_session_id})");
    Ok(ScreenMediaStream {
        client,
        audio_udp,
        video_udp,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_phones_own_words_are_found() {
        let mut d = plist::Dictionary::new();
        d.insert("$objects".into(), plist::Value::Array(["$null", "NSLocalizedDescription", "The device is locked."].map(|s| s.into()).to_vec()));
        let mut b = vec![];
        plist::Value::Dictionary(d).to_writer_binary(&mut b).unwrap();
        let e = format!(r#"CoreDevice(DeviceError("Dictionary({{\"userInfo\": Data({b:?}), \"code\": Integer(3)}})"))"#);
        assert_eq!(super::said(&e).as_deref(), Some("The device is locked."));
        assert_eq!(super::said("Timeout"), None);
    }
}
