// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::host::agents::Answer;
use serde_json::Value;
use serde_json::json;

use super::input::At;

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAoAAAAUCAIAAAA7jDsBAAAAFUlEQVR4nGNQaLiABzGMSo9KU0saALJBH5BPc5+aAAAAAElFTkSuQmCC";

struct Rig {
    host: Arc<Host>,
    link: u64,
    thread: String,
    generation: u64,
    /// Sent to G7 Link and not looked at yet.
    sent: std::sync::Mutex<std::collections::VecDeque<PhoneUseEvent>>,
    _dir: tempfile::TempDir,
}

impl Rig {
    fn new() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let host = crate::host::test_host(dir.path(), APPROVAL_LIFETIME_MS);
        let link = host.hub.test_phone_link();
        let (thread, generation, rx) = host.test_thread(AgentId::Claude);
        std::mem::forget(rx);
        Rig { host, link, thread, generation, sent: Default::default(), _dir: dir }
    }

    /// The agent calls a tool; what it reads arrives on the handle.
    fn call(&self, tool: &str, input: Value) -> tokio::task::JoinHandle<BridgePhoneResult> {
        let (host, thread, generation) = (self.host.clone(), self.thread.clone(), self.generation);
        let p = BridgePhoneParams { tool: tool.into(), input, tool_use_id: "toolu_1".into() };
        tokio::spawn(async move { host.bridge_phone(&thread, generation, p).await })
    }

    fn take(&self) -> Option<PhoneUseEvent> {
        let mut sent = self.sent.lock().unwrap();
        for line in self.host.hub.test_lines(self.link) {
            let line: EventLine = serde_json::from_str(&line).unwrap();
            if let Some(Event::UiPhone(event)) = Event::from_line(&line) {
                sent.push_back(event);
            }
        }
        sent.pop_front()
    }

    /// The next action G7 Link is asked for.
    async fn asked(&self) -> PhoneUseEvent {
        for _ in 0..1000 {
            if let Some(event) = self.take() {
                return event;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("G7 Link wasn't asked");
    }

    async fn done(&self, p: UiPhoneDoneParams) -> Result<(), RpcError> {
        self.host.ui_phone_done(ClientKind::Link, self.link, p).await
    }

    async fn picture(&self, request: &str) {
        self.picture_with(request, Vec::new()).await;
    }

    async fn picture_with(&self, request: &str, elements: Vec<PhoneElement>) {
        let png = data_encoding::BASE64.decode(PNG.as_bytes()).unwrap();
        let image = self.host.images.as_ref().unwrap().add_bytes("app.png", png, "link").await.unwrap();
        let p = UiPhoneDoneParams {
            request: request.into(),
            image: Some(image.id.clone()),
            elements,
            ..Default::default()
        };
        self.done(p).await.unwrap();
    }

    async fn pending(&self) -> Approval {
        for _ in 0..1000 {
            if let Some(a) = self.host.test_pending(&self.thread).pop() {
                return a;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("nobody was asked");
    }

    fn answer(&self, token: &str, decision: Decision) {
        self.host.approval_answer(token, decision, Origin::launcher(), None).unwrap();
    }

    async fn open(&self) -> BridgePhoneResult {
        let call = self.call("phone_open", json!({"app": "habits"}));
        let find = self.asked().await;
        self.done(UiPhoneDoneParams { request: find.request, target: Some(habits()), ..Default::default() })
            .await
            .unwrap();
        if !self.allowed() {
            let asked = self.pending().await;
            self.answer(&asked.token, Decision::Allow);
        }
        let open = self.asked().await;
        assert_eq!(
            open.action,
            PhoneAction::Open {
                device_id: "dev1".into(),
                package: "com.example.habits".into(),
                name: "Habits".into()
            }
        );
        self.picture(&open.request).await;
        call.await.unwrap()
    }

    fn allowed(&self) -> bool {
        self.host.lock_phone_use().threads.get(&self.thread).is_some_and(|u| !u.allowed.is_empty())
    }
}

fn habits() -> PhoneTarget {
    PhoneTarget {
        device_id: "dev1".into(),
        device_name: "Pixel 8 Pro".into(),
        package: "com.example.habits".into(),
        name: "Habits".into(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_app_is_asked_about_once_then_used() {
    let rig = Rig::new();
    let call = rig.call("phone_open", json!({"app": "habits"}));
    let find = rig.asked().await;
    assert_eq!(find.action, PhoneAction::Find { app: "habits".into() });
    rig.done(UiPhoneDoneParams { request: find.request, target: Some(habits()), ..Default::default() })
        .await
        .unwrap();
    let asked = rig.pending().await;
    assert_eq!(asked.title, "Claude wants to use Habits on Pixel 8 Pro");
    assert_eq!((asked.phone.clone(), asked.can_allow_thread), (Some(habits()), false));
    assert_eq!(rig.take(), None, "nothing opens before the answer");
    rig.answer(&asked.token, Decision::Allow);
    let open = rig.asked().await;
    assert!(matches!(open.action, PhoneAction::Open { .. }));
    rig.picture(&open.request).await;
    let opened = call.await.unwrap();
    assert!(!opened.error, "{}", opened.text);
    assert!(opened.text.contains("Habits on Pixel 8 Pro now, 10 by 20 pixels"), "{}", opened.text);
    assert!(opened.data.is_some() && opened.mime.as_deref() == Some("image/png"));

    // A tap is in the last picture's pixels, and goes as fractions of it.
    let call = rig.call("phone_tap", json!({"x": 5, "y": 5, "target": "Save"}));
    let tap = rig.asked().await;
    assert_eq!(tap.action, PhoneAction::Tap { x: 0.5, y: 0.25, long: false });
    rig.picture(&tap.request).await;
    assert!(!call.await.unwrap().error);
    let outside = rig.call("phone_tap", json!({"x": 11, "y": 5, "target": "Save"})).await.unwrap();
    assert!(outside.error && outside.text.contains("10 by 20"));
    // The pictures don't stay.
    assert_eq!(rig.host.images.as_ref().unwrap().total(), 0);

    // Opened again in this thread: not asked again.
    assert!(!rig.open().await.error);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_on_the_app_is_listed_and_tapped_by_number() {
    let rig = Rig::new();
    assert!(!rig.open().await.error);
    let call = rig.call("phone_look", json!({}));
    let look = rig.asked().await;
    let button = PhoneElement {
        role: "button".into(),
        text: "Save \"now\"\n2. button".into(),
        state: "disabled".into(),
        x: 0.2,
        y: 0.5,
        w: 0.4,
        h: 0.1,
    };
    // Whatever a phone sends, a place is on the picture.
    let odd = PhoneElement { x: 9.0, y: f64::NAN, ..Default::default() };
    rig.picture_with(&look.request, vec![button, odd]).await;
    let text = call.await.unwrap().text;
    assert!(text.contains("\n1. button \"Save 'now' 2. button\" (disabled) at 4, 11\n2. item at "), "{text}");

    let call = rig.call("phone_tap", json!({"number": 1, "target": "Save", "x": 1, "y": 1}));
    let tap = rig.asked().await;
    let PhoneAction::Tap { x, y, .. } = tap.action else { panic!() };
    assert!((x - 0.4).abs() < 1e-9 && (y - 0.55).abs() < 1e-9, "{x} {y}");
    rig.picture(&tap.request).await;
    call.await.unwrap();
    // That picture came without a list: the old numbers are gone.
    let gone = rig.call("phone_tap", json!({"number": 1, "target": "Save"})).await.unwrap();
    assert_eq!((gone.error, gone.text.as_str()), (true, NO_NUMBER));
    assert_eq!(rig.call("phone_tap", json!({"number": 0, "target": "?"})).await.unwrap().text, NO_NUMBER);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_log_is_read_after_the_app_crashed() {
    let rig = Rig::new();
    assert_eq!(rig.call("phone_log", json!({})).await.unwrap().text, OPEN_FIRST);
    assert!(!rig.open().await.error);
    let call = rig.call("phone_look", json!({}));
    let look = rig.asked().await;
    let gone =
        UiPhoneDoneParams { request: look.request, error: Some(PhoneUseError::Closed), ..Default::default() };
    rig.done(gone).await.unwrap();
    assert!(call.await.unwrap().text.contains("phone_log"));

    let call = rig.call("phone_log", json!({}));
    let asked = rig.asked().await;
    assert_eq!(
        asked.action,
        PhoneAction::Log { device_id: "dev1".into(), package: "com.example.habits".into() }
    );
    let log = format!("{}\nFATAL EXCEPTION: main", "old line\n".repeat(MAX_PHONE_LOG));
    rig.done(UiPhoneDoneParams { request: asked.request, log: Some(log), ..Default::default() })
        .await
        .unwrap();
    let read = call.await.unwrap();
    assert!(!read.error && read.text.ends_with("FATAL EXCEPTION: main"), "{}", read.text.len());
    assert!(read.text.len() < MAX_PHONE_LOG + 400 && read.data.is_none());

    // Not once the user pressed Stop.
    rig.host.ui_phone_stop(ClientKind::Link, &rig.thread).unwrap();
    assert_eq!(rig.call("phone_log", json!({})).await.unwrap().text, STOPPED);
    assert_eq!(rig.take(), None);
}

/// Many apps ask for a permission as they start: the window stays, for
/// the user to answer it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_app_that_opens_behind_a_question_stays_open() {
    let rig = Rig::new();
    assert!(!rig.open().await.error);
    let call = rig.call("phone_open", json!({"app": "habits"}));
    let find = rig.asked().await;
    rig.done(UiPhoneDoneParams { request: find.request, target: Some(habits()), ..Default::default() })
        .await
        .unwrap();
    // The one before isn't closed from here: the user may have it.
    let open = rig.asked().await;
    assert!(matches!(open.action, PhoneAction::Open { .. }));
    let covered = UiPhoneDoneParams {
        request: open.request,
        error: Some(PhoneUseError::OtherApp),
        ..Default::default()
    };
    rig.done(covered).await.unwrap();
    assert!(call.await.unwrap().error);
    assert_eq!(rig.take(), None, "not closed");
    let call = rig.call("phone_look", json!({}));
    let look = rig.asked().await;
    assert_eq!(look.action, PhoneAction::Look);
    rig.picture(&look.request).await;
    assert!(!call.await.unwrap().error);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_closes_it_and_it_must_ask_again() {
    let rig = Rig::new();
    assert!(!rig.open().await.error);
    let call = rig.call("phone_look", json!({}));
    let look = rig.asked().await;
    assert!(rig.host.ui_phone_stop(ClientKind::Launcher, &rig.thread).is_err());
    rig.host.ui_phone_stop(ClientKind::Link, &rig.thread).unwrap();
    assert_eq!(rig.asked().await.action, PhoneAction::Close);
    // What was on its way brings no picture any more.
    rig.picture(&look.request).await;
    let looked = call.await.unwrap();
    assert!(looked.error && looked.data.is_none());
    assert_eq!(looked.text, STOPPED);
    assert_eq!(rig.call("phone_look", json!({})).await.unwrap().text, STOPPED);
    assert!(!rig.allowed());
    assert!(!rig.open().await.error, "asked and allowed once more");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn while_the_user_has_the_app_the_agent_waits() {
    let rig = Rig::new();
    assert!(!rig.open().await.error);
    // What nobody held gives up soon; what the user has doesn't.
    rig.host.lock_phone_use().wait = Duration::from_millis(50);
    assert_eq!(rig.call("phone_look", json!({})).await.unwrap().text, NO_ANSWER);
    assert_eq!(rig.asked().await.action, PhoneAction::Look);
    rig.host.lock_phone_use().wait = Duration::from_millis(500);

    let call = rig.call("phone_tap", json!({"x": 5, "y": 5, "target": "Save"}));
    let tap = rig.asked().await;
    let hold = |link, request: &str| rig.host.ui_phone_hold(ClientKind::Link, link, request);
    assert!(hold(rig.link + 1, &tap.request).is_err(), "only the G7 Link that was asked");
    assert!(rig.host.ui_phone_hold(ClientKind::Launcher, rig.link, &tap.request).is_err());
    hold(rig.link, &tap.request).unwrap();
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(!call.is_finished());

    let png = data_encoding::BASE64.decode(PNG.as_bytes()).unwrap();
    let image = rig.host.images.as_ref().unwrap().add_bytes("app.png", png, "link").await.unwrap();
    rig.done(UiPhoneDoneParams {
        request: tap.request.clone(),
        image: Some(image.id.clone()),
        given_back: true,
        ..Default::default()
    })
    .await
    .unwrap();
    let tapped = call.await.unwrap();
    assert!(!tapped.error && tapped.text.starts_with(GIVEN_BACK), "{}", tapped.text);
    assert!(hold(rig.link, &tap.request).is_err(), "nothing waits for it any more");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_waits_for_the_user_too() {
    let rig = Rig::new();
    assert_eq!(rig.call("phone_close", json!({})).await.unwrap().text, "The app is closed.");
    assert_eq!(rig.take(), None, "nothing was open");
    assert!(!rig.open().await.error);
    rig.host.lock_phone_use().wait = Duration::from_millis(200);
    let call = rig.call("phone_close", json!({}));
    let close = rig.asked().await;
    assert_eq!(close.action, PhoneAction::Close);
    rig.host.ui_phone_hold(ClientKind::Link, rig.link, &close.request).unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!call.is_finished());
    let closed = UiPhoneDoneParams {
        request: close.request,
        error: Some(PhoneUseError::Closed),
        ..Default::default()
    };
    rig.done(closed).await.unwrap();
    let closed = call.await.unwrap();
    assert!(!closed.error && closed.text == "The app is closed.");
    assert_eq!(rig.call("phone_look", json!({})).await.unwrap().text, OPEN_FIRST);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_that_stopped_meanwhile_opens_nothing() {
    let rig = Rig::new();
    assert!(!rig.open().await.error);
    let found = |find: PhoneUseEvent| UiPhoneDoneParams {
        request: find.request,
        target: Some(habits()),
        ..Default::default()
    };
    // Its turn was stopped while the phone looked for the app.
    let call = rig.call("phone_open", json!({"app": "habits"}));
    let found_it = found(rig.asked().await);
    let state = |state| rig.host.lock_reg().threads.get_mut(&rig.thread).unwrap().info.state = state;
    state(State::Interrupted);
    rig.done(found_it).await.unwrap();
    assert_eq!(call.await.unwrap().text, STOPPED);
    state(State::Working);
    // Its process ended.
    let call = rig.call("phone_open", json!({"app": "habits"}));
    let found_it = found(rig.asked().await);
    rig.host.phone_close(&rig.thread, Some(rig.generation));
    assert_eq!(rig.asked().await.action, PhoneAction::Close);
    rig.done(found_it).await.unwrap();
    assert_eq!(call.await.unwrap().text, STOPPED);
    assert_eq!(rig.take(), None);
}

#[tokio::test]
async fn the_tools_stay_once_g7_link_was_here() {
    let dir = tempfile::tempdir().unwrap();
    let host = crate::host::test_host(dir.path(), APPROVAL_LIFETIME_MS);
    assert!(!host.phone_offered());
    host.phone_link_opened();
    assert!(host.phone_offered());
    assert!(PhoneUse::load(&host.config.data_dir).seen, "also after the host starts again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn denied_opens_nothing() {
    let rig = Rig::new();
    let call = rig.call("phone_open", json!({"app": "habits"}));
    let find = rig.asked().await;
    rig.done(UiPhoneDoneParams { request: find.request, target: Some(habits()), ..Default::default() })
        .await
        .unwrap();
    let asked = rig.pending().await;
    rig.answer(&asked.token, Decision::Deny);
    let denied = call.await.unwrap();
    assert!(denied.error);
    assert_eq!(Some(denied.text), Answer::Deny(crate::host::agents::DenyReason::User).deny_message());
    assert_eq!(rig.take(), None);
    assert!(!rig.allowed());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refusals_say_why() {
    let rig = Rig::new();
    assert_eq!(rig.call("phone_look", json!({})).await.unwrap().text, OPEN_FIRST);
    let call = rig.call("phone_open", json!({"app": "Bank"}));
    let find = rig.asked().await;
    let none = UiPhoneDoneParams {
        request: find.request.clone(),
        error: Some(PhoneUseError::NoApp),
        apps: vec!["Habits".into()],
        ..Default::default()
    };
    // Not from another connection.
    let other = rig.host.hub.test_phone_link();
    assert_eq!(
        rig.host.ui_phone_done(ClientKind::Link, other, none.clone()).await.unwrap_err().code,
        ErrorCode::NotFound
    );
    rig.done(none.clone()).await.unwrap();
    let told = call.await.unwrap();
    assert!(told.error && told.text.contains("\"Bank\"") && told.text.contains("Habits"), "{}", told.text);
    assert_eq!(rig.done(none).await.unwrap_err().code, ErrorCode::NotFound, "answered once");
    rig.host.hub.test_close(other);

    rig.host.hub.test_close(rig.link);
    assert_eq!(rig.call("phone_open", json!({"app": "habits"})).await.unwrap().text, NOT_OPEN);
    if let Some(entry) = rig.host.lock_reg().threads.get_mut(&rig.thread) {
        entry.info.mode = Mode::Plan;
    }
    assert_eq!(rig.call("phone_open", json!({"app": "habits"})).await.unwrap().text, PLAN);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_phone_one_thread_and_it_closes_with_its_agent() {
    let rig = Rig::new();
    assert!(!rig.open().await.error);
    let (other, generation, _rx) = rig.host.test_thread(AgentId::Codex);
    rig.host
        .lock_phone_use()
        .threads
        .entry(other.clone())
        .or_default()
        .allowed
        .insert(("dev1".into(), "com.example.habits".into()));
    let call = {
        let host = rig.host.clone();
        let p = BridgePhoneParams {
            tool: "phone_open".into(),
            input: json!({"app": "habits"}),
            tool_use_id: String::new(),
        };
        tokio::spawn(async move { host.bridge_phone(&other, generation, p).await })
    };
    let find = rig.asked().await;
    rig.done(UiPhoneDoneParams { request: find.request, target: Some(habits()), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(call.await.unwrap().text, IN_USE);

    // A process that isn't the one that opened it closes nothing.
    rig.host.phone_close(&rig.thread, Some(rig.generation + 7));
    assert_eq!(rig.take(), None);
    rig.host.phone_close(&rig.thread, Some(rig.generation));
    assert_eq!(rig.asked().await.action, PhoneAction::Close);
    assert!(rig.allowed(), "allowed until the thread ends");
    rig.host.phone_thread_gone(&rig.thread);
    assert!(!rig.allowed());
}

#[test]
fn inputs_are_checked() {
    assert!(wanted("phone_open", &json!({"app": "  "})).is_err());
    assert!(wanted("phone_type", &json!({"text": "x".repeat(MAX_PHONE_TEXT + 1)})).is_err());
    assert!(wanted("phone_tap", &json!({"x": 1})).is_err());
    assert!(wanted("phone_scroll", &json!({"direction": "in"})).is_err());
    assert!(wanted("phone_home", &json!({})).is_err());
    for tool in TOOLS {
        let input = json!({"app": "a", "number": 2, "text": "a", "direction": "up"});
        assert!(wanted(tool, &input).is_ok(), "{tool}");
    }
    assert_eq!(
        wanted("phone_scroll", &json!({"direction": "down", "number": 2})),
        Ok(Wanted::Scroll { at: Some(At::Number(2)), dx: 0.0, dy: SCROLL })
    );
    assert_eq!(newest("a\nbé\nc", 4), "c");
    assert_eq!(newest("a\nb", 4), "a\nb");
    assert_eq!(mcp_title("github", "phone_tap", &json!({})), "github: phone_tap");
    assert_eq!(step_title("phone_open", &json!({"app": "Habits"})), "Phone: open Habits");
    assert_eq!(step_title("phone_look", &json!({})), "Phone: look at the app");
}
