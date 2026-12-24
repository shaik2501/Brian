//! Two profiles that differ only in capitals, in both orders. Every name here is made up.
use super::*;

type El = ((i32, i32, i32, i32), &'static str, &'static str);
const SMALL: &str = "marlow finch";
const BIG: &str = "Marlow Finch";

/// A picker with the two tiles side by side, in the order given.
fn picker(first: &'static str, second: &'static str) -> Vec<El> {
    vec![((0, 0, 400, 60), "Text", "Who's using Chrome?"), ((0, 100, 100, 200), "Button", first), ((110, 100, 210, 200), "Button", second), ((220, 100, 320, 200), "Button", "Devlin")]
}

fn orders() -> [Vec<El>; 4] {
    [picker(SMALL, BIG), picker(BIG, SMALL), picker("Open marlow finch profile", "Open Marlow Finch profile"), picker("Open Marlow Finch profile", "Open marlow finch profile")]
}

fn at(e: &El) -> (i32, i32) {
    ((e.0 .0 + e.0 .2) / 2, (e.0 .1 + e.0 .3) / 2)
}

fn pairs(list: &[El]) -> Vec<(&str, &str)> {
    list.iter().map(|e| (e.1, e.2)).collect()
}

#[test]
fn a_tile_name_is_read_out_of_the_words_around_it() {
    assert_eq!(tile_name("Open marlow finch profile"), SMALL);
    assert_eq!(tile_name("Marlow Finch (capital M)"), BIG);
    assert_eq!(tile_name("marlow finch (small letters)"), SMALL);
    assert_eq!(tile_name("Devlin"), "Devlin");
    assert_eq!(matching(&[BIG, SMALL], SMALL), [1]);
    assert_eq!(matching(&[SMALL, BIG], BIG), [1]);
    assert_eq!(matching(&["MARLOW FINCH"], SMALL), [0]);
    assert_eq!(matching(&[SMALL, BIG], "MARLOW FINCH"), [0, 1]);
    assert!(matching(&["Devlin"], SMALL).is_empty());
}

#[test]
fn the_chosen_twin_is_the_one_pressed_and_the_only_one_allowed() {
    for list in orders() {
        for (want, other) in [(SMALL, BIG), (BIG, SMALL)] {
            let hits = chosen_tiles(&list, want);
            assert_eq!(hits.len(), 1, "{want}: {list:?}");
            assert_eq!(tile_name(list[hits[0]].2), want);
            let wrong = list.iter().find(|e| tile_name(e.2) == other).unwrap();
            assert!(chosen_profile_guard(&list, "App", want, at(&list[hits[0]])).is_ok(), "{want}");
            assert!(chosen_profile_guard(&list, "App", want, at(wrong)).is_err(), "{want}");
        }
        // neither spelling: two fit, nothing is pressed
        assert_eq!(chosen_tiles(&list, "MARLOW FINCH").len(), 2);
        assert!(chosen_profile_guard(&list, "App", "MARLOW FINCH", at(&list[1])).is_err());
    }
}

#[test]
fn both_twins_are_listed_and_the_command_must_say_which() {
    for list in orders() {
        let p = pairs(&list);
        assert_eq!(page_tiles(&p).len(), 3, "{list:?}");
        for e in &list[1..3] {
            let small = tile_name(e.2) == SMALL;
            let right = if small { "open the marlow finch profile with all small" } else { "open the marlow finch profile with capital M" };
            let wrong = if small { "open the marlow finch profile with capital M" } else { "open the marlow finch profile with all small" };
            assert_eq!(profile_click(&p, "App", right, e.2), ProfileClick::Allowed, "{right} / {}", e.2);
            assert_eq!(profile_ask_needed(&list, "App", right, e.2, at(e)), None, "{right} / {}", e.2);
            for cmd in [wrong, "open the marlow finch profile"] {
                assert!(matches!(profile_click(&p, "App", cmd, e.2), ProfileClick::Ask(_)), "{cmd} / {}", e.2);
                assert!(profile_ask_needed(&list, "App", cmd, e.2, at(e)).is_some(), "{cmd} / {}", e.2);
            }
        }
    }
}

#[test]
fn an_answer_picks_its_twin_and_exactly_equal_names_stay_open() {
    for names in [[SMALL, BIG], [BIG, SMALL], ["Open marlow finch profile", "Open Marlow Finch profile"], ["Open Marlow Finch profile", "Open marlow finch profile"]] {
        let names: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        for (answer, want) in [("all small", SMALL), ("marlow finch capital M", BIG), ("marlow finch (small letters)", SMALL), ("Marlow Finch (capital M)", BIG)] {
            let k = crate::choice::profile_from_answers(&[answer.to_string()], &names);
            assert_eq!(k.map(|k| tile_name(&names[k])), Some(want.to_string()), "{answer} / {names:?}");
        }
        assert_eq!(crate::choice::profile_from_answers(&["marlow finch".to_string()], &names), None);
    }
    let same = picker("Devlin", "Devlin");
    assert_eq!(chosen_tiles(&same, "Devlin").len(), 3);
    assert!(chosen_profile_guard(&same, "App", "Devlin", at(&same[1])).is_err());
}

#[test]
fn the_card_says_where_it_goes_only_for_a_name_the_user_did_not_say() {
    let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(unsaid_name("send it to mallow pinch", &names(&["Marlow Finch"])), Some("Marlow Finch".into()));
    assert_eq!(unsaid_name("send hi to Marlow Finch", &names(&["marlow finch"])), None);
    assert_eq!(unsaid_name("close notepad", &names(&["Untitled", "Notepad"])), None);
    assert_eq!(unsaid_name("", &names(&["Devlin"])), None);
    assert_eq!(unsaid_name("send it", &[]), None);
}
