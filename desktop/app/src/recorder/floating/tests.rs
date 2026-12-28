// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

const SCREEN: Area = Area { x: 0, y: 0, width: 1920, height: 1080 };

/// Every letter is ten wide, and what's drawn is as large as it says.
const BRUSH: Brush = Brush {
    draw: |_, (width, height), _| vec![0; (width * height * 4) as usize],
    width: |text, _| text.chars().count() as f32 * 10.0,
};

fn area(x: u32, y: u32, width: u32, height: u32) -> Area {
    Area { x, y, width, height }
}

fn desk(monitors: &[Area]) -> Desk {
    let monitors = monitors.iter().map(|area| Monitor { name: String::new(), area: *area }).collect();
    Desk { monitors, work: None, scale: 1.0, clear: true }
}

fn spec() -> Spec {
    serde_json::from_str(
        r##"{ "says": "01:24", "trouble": "", "time": "#ffffff", "surface": "#f0101010",
              "line": "#333333", "text": "#eeeeee", "wide": 1920, "still": false,
              "font": { "family": "Any", "size": 14, "weight": 500 },
              "small": { "family": "Any", "size": 12, "weight": 400 },
              "buttons": [
                { "act": "stop", "label": "Stop and save", "color": "#ff0000", "path": "M4 4h8v8H4z",
                  "filled": true, "main": true, "apart": false },
                { "act": "pause", "label": "Pause", "color": "#ffffff", "path": "M8 4v16",
                  "filled": false, "main": false, "apart": false }
              ] }"##,
    )
    .expect("a spec")
}

#[test]
fn it_is_as_large_on_a_screen_with_larger_pixels() {
    let two = [area(0, 0, 2560, 1440), area(2560, 0, 1280, 720)];
    assert_eq!(larger(&desk(&two).monitors, 1920.0), Some(2.0));
    assert_eq!(larger(&desk(&two).monitors, 3840.0), Some(1.0));
    assert_eq!(larger(&[], 1920.0), None);
    assert_eq!(larger(&desk(&two).monitors, 0.0), None);
}

/// As large as it is at each edge.
fn size(side: Side) -> (u32, u32) {
    if side.stands() { (52, 300) } else { (340, 52) }
}

fn bar() -> Bar {
    Bar { spec: Arc::new(Mutex::new(spec())), brush: BRUSH, act: |_| {}, side: Mutex::default() }
}

fn at(side: Side, along: f32) -> Dock {
    Dock { side, along }
}

#[test]
fn it_is_at_the_edge_where_the_user_put_it() {
    let bars = Desk { work: Some(area(72, 32, 1848, 1048)), ..desk(&[SCREEN]) };
    let opened = |dock: Dock| place(&bars, Some(SCREEN), true, dock, size);
    let first = opened(Dock::default());
    assert_eq!(
        first,
        Some((Side::Left, area(86, 406, 52, 300))),
        "in the middle, not over the desktop's bars"
    );
    assert_eq!(opened(at(Side::Right, 0.0)), Some((Side::Right, area(1854, 46, 52, 300))));
    assert_eq!(opened(at(Side::Top, 1.0)), Some((Side::Top, area(1566, 46, 340, 52))));
    assert_eq!(opened(at(Side::Bottom, 0.5)), Some((Side::Bottom, area(826, 1014, 340, 52))));
    // Whatever the file says, and on any screen, all of it can be seen.
    for along in [f32::NAN, -4.0, 9.0] {
        for (screen, side) in
            Side::ALL.iter().flat_map(|side| [(SCREEN, *side), (area(0, 0, 320, 240), *side)])
        {
            let (_, there) = place(&desk(&[screen]), None, false, at(side, along), size).expect("a place");
            assert_eq!((there.x, there.y), {
                let inside = inside(there, screen);
                (inside.x, inside.y)
            });
        }
    }
}

#[test]
fn it_goes_to_the_edge_that_is_nearest() {
    let dropped = |x, y, (width, height)| nearest(area(x, y, width, height), SCREEN);
    assert_eq!(dropped(300, 390, size(Side::Left)), at(Side::Left, 0.5));
    assert_eq!(dropped(1500, 100, size(Side::Left)).side, Side::Top, "nearer to that than to the right");
    assert_eq!(dropped(1700, 760, size(Side::Left)).side, Side::Bottom);
    assert_eq!(dropped(1800, 300, size(Side::Left)).side, Side::Right);
    assert_eq!(dropped(790, 900, size(Side::Top)), at(Side::Bottom, 0.5));
    // It stays where it was let go of, as far as it fits there.
    let lies = dropped(0, 1020, size(Side::Top));
    assert_eq!((lies.side, lies.along), (Side::Bottom, 0.0));
    let there = docked(dropped(1200, 1000, size(Side::Top)), SCREEN, size(Side::Top), 14);
    assert!(there.x.abs_diff(1200) < 14 && there.y == 1080 - 52 - 14, "{there:?}");
}

#[test]
fn where_it_cannot_be_taken_out_it_is_beside_what_is_recorded() {
    let (left, second) = (Dock::default(), area(1920, 0, 1280, 720));
    let two = desk(&[SCREEN, second]);
    let opened = |desk: &Desk, taken| place(desk, taken, false, left, size).map(|(_, at)| at);
    assert!(opened(&two, Some(SCREEN)).is_some_and(|at| at.within(second) == Some(at)));
    assert!(opened(&two, Some(second)).is_some_and(|at| at.within(SCREEN) == Some(at)));
    // Nothing gets into a window's or the camera's own picture.
    assert_eq!(opened(&two, None), Some(area(14, 390, 52, 300)));

    let one = desk(&[SCREEN]);
    for taken in
        [area(400, 300, 800, 500), area(400, 500, 800, 580), area(0, 0, 900, 1080), area(0, 0, 1920, 1000)]
    {
        let at = opened(&one, Some(taken)).expect("a place beside it");
        assert!(at.within(taken).is_none() && at.within(SCREEN) == Some(at), "{taken:?}");
    }
    assert_eq!(opened(&one, Some(SCREEN)), None, "there's no other place");
    assert_eq!(place(&one, Some(SCREEN), true, left, size), Some((Side::Left, area(14, 390, 52, 300))));
}

#[test]
fn what_is_recorded_is_found_on_a_screen_that_counts_otherwise() {
    let desk = desk(&[area(0, 0, 2880, 1800)]);
    let ground = Ground { area: area(100, 50, 400, 300), pixels: false };
    assert_eq!(on_screen(ground, &desk, 1440.0), area(200, 100, 800, 600));
    assert_eq!(on_screen(Ground { pixels: true, ..ground }, &desk, 1440.0), ground.area);
    assert_eq!(on_screen(ground, &desk, 0.0), ground.area);
}

#[test]
fn each_button_is_where_it_is_drawn() {
    let bar = bar();
    let double = Desk { scale: 2.0, ..desk(&[SCREEN]) };
    let part = |x: i32, y: i32| bar.part(&double, (x * 2, y * 2));

    // Stop, the time and Pause below each other.
    let image = bar.image(&double, Some((1, true)));
    let high = 9 + 36 + 2 + 18 + 2 + 36 + 12;
    assert_eq!((image.width, image.height), (104, high * 2));
    assert!(image.is_whole());
    assert_eq!([part(26, 12), part(26, 44), part(26, 56), part(26, 70)], [Some(0), Some(0), None, Some(1)]);
    assert_eq!([part(3, 12), part(-5, 22), part(26, 400)], [None; 3]);
    let (tip, middle) = bar.tip(&double, 1).expect("it says what it does");
    assert_eq!((tip.width, tip.height, middle), ((50 + 22) * 2, 60, (52, (67 + 18) * 2)));

    // And beside each other.
    *lock(&bar.side) = Side::Bottom;
    let image = bar.image(&double, None);
    assert_eq!((image.width, image.height), ((9 + 36 + 2 + 62 + 2 + 36 + 12) * 2, 104));
    assert_eq!([part(12, 26), part(80, 26), part(114, 26)], [Some(0), None, Some(1)]);

    // What's wrong is said at the time.
    assert!(bar.tip(&double, 2).is_none());
    lock(&bar.spec).trouble = "The disk is almost full".into();
    assert_eq!(part(80, 26), Some(2));
    assert!(bar.tip(&double, 2).is_some());
}

#[test]
fn its_length_only_follows_how_long_the_time_is() {
    let narrow =
        Brush { width: |text, _| text.chars().map(|c| if c == '1' { 4.0 } else { 8.0 }).sum(), ..BRUSH };
    let long = |says: &str, side| Spec { says: says.into(), ..spec() }.layout(narrow, side).size;
    assert_eq!(long("11:11", Side::Top), long("08:42", Side::Top));
    assert!(long("1:11:11", Side::Top).0 > long("11:11", Side::Top).0);
    assert_eq!(long("1:11:11", Side::Left), long("11:11", Side::Left));
}

#[test]
fn what_is_drawn_is_what_there_is() {
    let count = |marks: &[Mark], is: fn(&Mark) -> bool| marks.iter().filter(|mark| is(mark)).count();
    let marks = |spec: &Spec, on, clear| spec.marks(&spec.layout(BRUSH, Side::Left), on, clear);
    let drawn = marks(&spec(), Some((1, false)), true);
    assert_eq!(count(&drawn, |mark| matches!(mark, Mark::Shape { .. })), 2);
    // The ground, behind Stop, and behind the button the pointer is on.
    assert_eq!(count(&drawn, |mark| matches!(mark, Mark::Box { .. })), 3);
    let Some(Mark::Shape { lines, fill, .. }) = drawn.iter().find(|mark| matches!(mark, Mark::Shape { .. }))
    else {
        panic!("no icon");
    };
    // 4 of 16, in the middle of the first button.
    let corner = |from: f32| from + (36.0 - 19.0) / 2.0 + 19.0 / 4.0;
    assert_eq!((*fill, lines[0][0]), (Color(0xFFFF_0000), (corner(8.0), corner(9.0))));

    let mut parted = spec();
    parted.buttons[1].apart = true;
    assert_eq!(parted.layout(BRUSH, Side::Left).size.1, spec().layout(BRUSH, Side::Left).size.1 + LINE);
    assert_eq!(count(&marks(&parted, None, true), |mark| matches!(mark, Mark::Box { .. })), 3);

    let square = marks(&spec(), None, false);
    let corners =
        square.iter().take(2).all(|mark| matches!(mark, Mark::Box { radius, .. } if *radius == 0.0));
    assert!(corners, "nothing shows through them here");
    assert!(serde_json::from_str::<Color>(r#""red""#).is_err());
    let many = Spec { buttons: vec![Button::default(); 50], ..spec() };
    assert_eq!(many.buttons().len(), MOST);
}
