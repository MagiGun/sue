use super::*;

#[test]
fn mixed_panel_selection_only_shares_the_property_being_changed() {
    let black = Style {
        width: 2.5,
        edge: 0.0,
        color: [0; 3],
    };
    let blue = Style {
        width: 7.0,
        edge: 2.5,
        color: [30, 75, 210],
    };
    let mut styles = [black, black, blue];
    restyle(&mut styles, &[0, 2], black, Style { edge: 1.5, ..black });
    assert_eq!(
        styles,
        [
            Style { edge: 1.5, ..black },
            black,
            Style { edge: 1.5, ..blue }
        ]
    );
    let before = styles[0];
    restyle(
        &mut styles,
        &[0, 2],
        before,
        Style {
            width: 6.0,
            ..before
        },
    );
    assert_eq!(styles[0].width, 6.0);
    assert_eq!(styles[2].width, 6.0);
    assert_eq!(styles[2].color, blue.color);
    assert_eq!(styles[1], black);
}
