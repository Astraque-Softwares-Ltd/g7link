// SPDX-License-Identifier: MPL-2.0

use super::*;

#[test]
fn pc_capture_results_name_a_transfer_and_a_plain_file() {
    let file = PcCaptureResult {
        transfer: "abcdefghijklmnop0123".into(),
        name: "G7 Link screenshot 2026-11-12 14.03.22.png".into(),
    };
    assert!(file.is_valid());
    let env = crate::Envelope::new(types::OK, &file).unwrap();
    let decoded: PcCaptureResult = crate::Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(decoded, file);
    assert!(!PcCaptureResult { transfer: "short".into(), ..file.clone() }.is_valid());
    assert!(!PcCaptureResult { transfer: "abcdefghijklmnop/123".into(), ..file.clone() }.is_valid());
    for name in ["", "..", "a/b.png", "a\nb.png"] {
        assert!(!PcCaptureResult { name: name.into(), ..file.clone() }.is_valid(), "{name}");
    }

    // A recording that ended without a file says so by leaving it out.
    let empty = PcCaptureRecordEnded::default();
    let ended = crate::Envelope::new(types::PC_CAPTURE_RECORD_ENDED, &empty).unwrap();
    assert_eq!(ended.body::<PcCaptureRecordEnded>().unwrap().file, None);
    let with_file = PcCaptureRecordEnded { file: Some(file.clone()) };
    let env = crate::Envelope::new(types::PC_CAPTURE_RECORD_ENDED, &with_file).unwrap();
    assert_eq!(env.body::<PcCaptureRecordEnded>().unwrap(), with_file);
}
