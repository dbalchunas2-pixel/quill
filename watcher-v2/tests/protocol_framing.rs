use quill_everywhere_common::protocol::{FieldRole, FieldSnapshot, WatcherEvent};
use watcher_v2::framing::{
    decode_event_line, encode_event_line, encode_frame, try_decode_frame, FrameError,
    MAX_FRAME_BYTES,
};

fn sample_snapshot() -> FieldSnapshot {
    FieldSnapshot {
        app_id: "com.apple.Notes".into(),
        app_name: "Notes".into(),
        role: FieldRole::Text,
        ax_role: "AXTextArea".into(),
        text: "hello\nworld — café".into(),
        selection: Some((0, 5)),
    }
}

#[test]
fn watcher_event_json_line_roundtrips_all_variants() {
    let snap = sample_snapshot();
    let events = vec![
        WatcherEvent::Focused(snap.clone()),
        WatcherEvent::Changed(FieldSnapshot {
            selection: None,
            ..snap
        }),
        WatcherEvent::Blurred,
    ];

    for ev in events {
        let line = encode_event_line(&ev).expect("encode_event_line");
        assert!(!line.contains('\n'), "JSON line must be single-line: {line:?}");
        let decoded = decode_event_line(&line).expect("decode_event_line");
        assert_eq!(decoded, ev);
    }
}

#[test]
fn decode_event_line_accepts_trailing_newline_and_crlf() {
    let ev = WatcherEvent::Blurred;
    let line = encode_event_line(&ev).unwrap();
    assert_eq!(decode_event_line(&format!("{line}\n")).unwrap(), ev);
    assert_eq!(decode_event_line(&format!("{line}\r\n")).unwrap(), ev);
}

#[test]
fn length_prefixed_frame_uses_big_endian_u32_header() {
    let payload = br#"{"Focused":{"app_id":"a","app_name":"A","role":"Text","ax_role":"AXTextField","text":"hi","selection":null}}"#;
    let frame = encode_frame(payload).expect("encode_frame");

    let expected_len = (payload.len() as u32).to_be_bytes();
    assert_eq!(&frame[..4], &expected_len);
    assert_eq!(&frame[4..], payload);
}

#[test]
fn try_decode_frame_handles_partial_and_multi_frame_buffers() {
    let ev1 = WatcherEvent::Focused(sample_snapshot());
    let ev2 = WatcherEvent::Changed(sample_snapshot());
    let ev3 = WatcherEvent::Blurred;

    let mut stream = Vec::new();
    stream.extend_from_slice(&encode_frame(encode_event_line(&ev1).unwrap().as_bytes()).unwrap());
    stream.extend_from_slice(&encode_frame(encode_event_line(&ev2).unwrap().as_bytes()).unwrap());
    stream.extend_from_slice(&encode_frame(encode_event_line(&ev3).unwrap().as_bytes()).unwrap());

    // Partial header (< 4 bytes) returns None without consuming.
    let mut buf = stream[..2].to_vec();
    assert_eq!(try_decode_frame(&mut buf).unwrap(), None);
    assert_eq!(buf.len(), 2);

    // Partial body returns None without consuming.
    let mut buf = stream[..10].to_vec();
    assert_eq!(try_decode_frame(&mut buf).unwrap(), None);
    assert_eq!(buf.len(), 10);

    // Full concatenated stream decodes all 3 events in order.
    let mut buf = stream;
    let mut decoded = Vec::new();
    while let Some(payload) = try_decode_frame(&mut buf).unwrap() {
        let s = std::str::from_utf8(&payload).unwrap();
        decoded.push(decode_event_line(s).unwrap());
    }
    assert_eq!(decoded, vec![ev1, ev2, ev3]);
    assert!(buf.is_empty());
}

#[test]
fn zero_length_and_oversized_frames_are_rejected() {
    assert_eq!(encode_frame(&[]), Err(FrameError::Empty));

    let mut zero_buf = 0u32.to_be_bytes().to_vec();
    assert_eq!(try_decode_frame(&mut zero_buf), Err(FrameError::Empty));

    let oversized = vec![b'a'; MAX_FRAME_BYTES + 1];
    assert_eq!(
        encode_frame(&oversized),
        Err(FrameError::TooLarge(MAX_FRAME_BYTES + 1))
    );

    let mut big_header = ((MAX_FRAME_BYTES + 1) as u32).to_be_bytes().to_vec();
    assert_eq!(
        try_decode_frame(&mut big_header),
        Err(FrameError::TooLarge(MAX_FRAME_BYTES + 1))
    );
}
