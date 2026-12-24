// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

#[test]
fn continuity_camera_messages_round_trip() {
    let req = CameraCaptureRequest { request_id: "req-1".into(), mode: CameraCaptureMode::Scan };
    let env = Envelope::new(types::CAMERA_CAPTURE_REQUEST, &req).unwrap();
    let back: CameraCaptureRequest = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, req);

    let ok = CameraCaptureOk { request_id: "req-1".into() };
    let env_ok = Envelope::new(types::OK, &ok).unwrap();
    let back_ok: CameraCaptureOk = Envelope::from_cbor(&env_ok.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back_ok, ok);

    let cancel = CameraCaptureCancel { request_id: "req-1".into(), reason: Some("user dismissed".into()) };
    let env_cancel = Envelope::new(types::CAMERA_CAPTURE_CANCEL, &cancel).unwrap();
    let back_cancel: CameraCaptureCancel =
        Envelope::from_cbor(&env_cancel.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back_cancel, cancel);

    let meta = CameraCaptureResultMeta {
        request_id: "req-1".into(),
        mode: CameraCaptureMode::Photo,
        file_name: "IMG_20260409.jpg".into(),
        mime: "image/jpeg".into(),
        size: 12345,
        width: 1920,
        height: 1080,
    };
    let env_meta = Envelope::new(continuity_camera::RESULT_META, &meta).unwrap();
    let back_meta: CameraCaptureResultMeta =
        Envelope::from_cbor(&env_meta.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back_meta, meta);
}
