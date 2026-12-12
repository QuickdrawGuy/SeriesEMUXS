use super::*;

#[test]
pub(in crate::Title::Prompts::Playstation::Tests) fn every_drawn_outline_is_closed_and_stays_in_the_cell() {
    let in_cell = |point: Twips| point.iter().all(|&at| (0.0..=1280.0).contains(&at));
    let outlines: Vec<Vec<Contour<Twips>>> = [
        Symbol::Cross,
        Symbol::Circle,
        Symbol::Square,
        Symbol::Triangle,
    ]
    .into_iter()
    .map(|face| symbol(face, [640.0, 640.0], 640.0))
    .collect();
    for contours in &outlines {
        assert!(contours.iter().flat_map(Contour::points).all(in_cell));
        for contour in rounded(contours) {
            assert_eq!(contour.edges.last().unwrap().points()[1], contour.start);
        }
    }

    let original = title_like();
    let redrawn = playstation(&original, &square).unwrap();
    let mut larger: Vec<u16> = [
        PadControl::View,
        PadControl::Menu,
        PadControl::LeftShoulder,
        PadControl::RightShoulder,
    ]
    .map(|control| front(control) - 2)
    .to_vec();
    larger.push(front(PadControl::View));
    larger.extend(
        [PadControl::LeftShoulder, PadControl::RightShoulder].map(|control| front(control) - 1),
    );
    for ((_, before), (id, after)) in looks(&original).into_iter().zip(looks(&redrawn)) {
        let after = after.unwrap();

        let label = |shoulder| front(shoulder) == id;
        let bumper = label(PadControl::LeftShoulder) || label(PadControl::RightShoulder);
        if Some(after) != before && !larger.contains(&id) && !bumper {
            assert!(after.low.x >= 0 && after.low.y >= 0, "{id}");
            assert!(after.high.x <= 1280 && after.high.y <= 1280, "{id}");
        }
    }
}

#[test]
pub(in crate::Title::Prompts::Playstation::Tests) fn a_movie_with_too_few_icons_is_left_as_it_is() {
    let mut icons = known_icons();
    icons.retain(|&(number, _)| number >= 21);
    icons.truncate(19);

    assert_eq!(
        playstation(&icon_movie(&icons), &square),
        Err(Refusal::NotIconMovie)
    );
}

#[test]
pub(in crate::Title::Prompts::Playstation::Tests) fn the_triangle_is_drawn_in_evenly() {
    let corners = triangle_corners([0.0, 0.0], 600.0);
    let inner = inset(corners, 100.0);

    let distance = |point: Twips, a: Twips, b: Twips| {
        ((b[0] - a[0]) * (a[1] - point[1]) - (a[0] - point[0]) * (b[1] - a[1])).abs()
            / (b[0] - a[0]).hypot(b[1] - a[1])
    };
    for index in 0..3 {
        let (a, b) = (corners[index], corners[(index + 1) % 3]);
        for corner in [inner[index], inner[(index + 1) % 3]] {
            assert!((distance(corner, a, b) - 100.0).abs() < 1e-6);
        }
    }
    let filled = polygon(&corners, true);
    assert_eq!(filled.edges.last().unwrap().points()[1], filled.start);
}
