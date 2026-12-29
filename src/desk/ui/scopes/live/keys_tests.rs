use super::*;

#[test]
fn continue_lists_only_on_the_editors_own_newline_gesture() {
    for (mode, enter, shift_enter) in [
        (Mode::Document, true, false),
        (
            Mode::Message {
                enter_breaks: false,
            },
            false,
            true,
        ),
        (Mode::Message { enter_breaks: true }, true, true),
    ] {
        for (secondary, shift, expected) in [
            (false, false, enter),
            (false, true, shift_enter),
            (true, false, false),
            (true, true, false),
        ] {
            assert_eq!(
                mode.continue_list(&input::Enter { secondary, shift }),
                expected
            );
        }
    }
}
