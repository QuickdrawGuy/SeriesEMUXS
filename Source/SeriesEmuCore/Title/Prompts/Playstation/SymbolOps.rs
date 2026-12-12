use super::*;

pub(in crate::Title::Prompts::Playstation) type Twips = [f64; 2];

pub(in crate::Title::Prompts::Playstation) const CELL_MIDDLE: Twips = [CELL_TWIPS as f64 / 2.0; 2];

pub(in crate::Title::Prompts::Playstation) const LETTER_IN_DISC: f64 = 0.46;

pub(in crate::Title::Prompts::Playstation) const CIRCLE: [f64; 2] = [0.715, 0.105];

pub(in crate::Title::Prompts::Playstation) const TRIANGLE: [f64; 2] = [0.755, 0.12];

pub(in crate::Title::Prompts::Playstation) const SQUARE: [f64; 2] = [0.62, 0.10];

pub(in crate::Title::Prompts::Playstation) const CROSS: [f64; 2] = [0.63, 0.12];

pub(in crate::Title::Prompts::Playstation) const TRIANGLE_HEIGHT: f64 = 0.9;

pub(in crate::Title::Prompts::Playstation) const TRIANGLE_RAISE: f64 = 0.11;

pub(in crate::Title::Prompts::Playstation) const STICK_LETTERING: [f64; 2] = [0.71, 0.46];

pub(in crate::Title::Prompts::Playstation) const TOUCHPAD_TOP: f64 = 1.2;

pub(in crate::Title::Prompts::Playstation) const TOUCHPAD_BOTTOM: f64 = 1.0;

pub(in crate::Title::Prompts::Playstation) const TOUCHPAD_HEIGHT: f64 = 0.5;

pub(in crate::Title::Prompts::Playstation) const TOUCHPAD_BOW: f64 = 0.06;

pub(in crate::Title::Prompts::Playstation) const OPTIONS_PILL: [f64; 2] = [0.32, 0.544];

pub(in crate::Title::Prompts::Playstation) const OPTIONS_LINES: [f64; 3] = [0.48, 0.096, 0.08];

pub(in crate::Title::Prompts::Playstation) const OPTIONS_GAP: f64 = 0.112;

pub(in crate::Title::Prompts::Playstation) const TAG_HEIGHT: f64 = 1.0 / 0.56;

pub(in crate::Title::Prompts::Playstation) const TAG_WIDTH: f64 = 1.2;

pub(in crate::Title::Prompts::Playstation) const TAG_CORNER: f64 = 0.2;

pub(in crate::Title::Prompts::Playstation) const TAG_LETTERING: [f64; 2] = [0.76, 0.56];

pub(in crate::Title::Prompts::Playstation) const BUMPER_TAG: f64 = 1.5;

pub(in crate::Title::Prompts::Playstation) const DPAD_REACH: f64 = 0.45;

pub(in crate::Title::Prompts::Playstation) const DPAD_WIDTH: f64 = 0.28;

pub(in crate::Title::Prompts::Playstation) const DPAD_GAP: f64 = 0.05;

pub(in crate::Title::Prompts::Playstation) const DPAD_PRESSED: [u8; 4] = [0xFF; 4];

pub(in crate::Title::Prompts::Playstation) const DPAD_IDLE: [u8; 4] = [0x8A, 0x8A, 0x8A, 0xFF];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::Title::Prompts::Playstation) enum Symbol {
    Cross,
    Circle,
    Square,
    Triangle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::Title::Prompts::Playstation) enum Redraw {
    Face(Symbol),

    Bumper(&'static str),

    Trigger(&'static str),

    Stick(&'static str),

    Touchpad,

    Options,

    Dpad(&'static [PadControl]),
}

pub(in crate::Title::Prompts::Playstation) fn redraw(controls: &'static [PadControl]) -> Option<Redraw> {
    use PadControl as C;
    let pad = |control: &PadControl| matches!(control, C::Up | C::Down | C::Left | C::Right);
    Some(match controls {
        [C::A] => Redraw::Face(Symbol::Cross),
        [C::B] => Redraw::Face(Symbol::Circle),
        [C::X] => Redraw::Face(Symbol::Square),
        [C::Y] => Redraw::Face(Symbol::Triangle),
        [C::LeftShoulder] => Redraw::Bumper("L1"),
        [C::RightShoulder] => Redraw::Bumper("R1"),
        [C::LeftTrigger] => Redraw::Trigger("L2"),
        [C::RightTrigger] => Redraw::Trigger("R2"),
        [C::LeftStick] => Redraw::Stick("L3"),
        [C::RightStick] => Redraw::Stick("R3"),
        [C::View] => Redraw::Touchpad,
        [C::Menu] => Redraw::Options,
        _ if !controls.is_empty() && controls.iter().all(pad) => Redraw::Dpad(controls),
        _ => return None,
    })
}

pub(in crate::Title::Prompts::Playstation) fn turning(points: &[Twips]) -> f64 {
    let next = points.iter().cycle().skip(1);
    points
        .iter()
        .zip(next)
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum()
}

pub(in crate::Title::Prompts::Playstation) fn polygon(points: &[Twips], filled: bool) -> Contour<Twips> {
    let mut points = points.to_vec();
    if (turning(&points) > 0.0) != filled {
        points.reverse();
    }
    let start = points[0];
    Contour {
        start,
        edges: points[1..]
            .iter()
            .chain([&start])
            .map(|&point| Edge::Line(point))
            .collect(),
    }
}

pub(in crate::Title::Prompts::Playstation) fn circle(middle: Twips, radius: f64, filled: bool) -> Contour<Twips> {
    const CURVES: u32 = 8;
    let step = TAU / f64::from(CURVES) * if filled { 1.0 } else { -1.0 };
    let reach = radius / (step / 2.0).cos();
    let at = |angle: f64, from: f64| {
        [
            middle[0] + from * angle.cos(),
            middle[1] + from * angle.sin(),
        ]
    };
    let start = at(0.0, radius);
    let edges = (1..=CURVES)
        .map(|index| Edge::Curve {
            control: at((f64::from(index) - 0.5) * step, reach),
            to: if index == CURVES {
                start
            } else {
                at(f64::from(index) * step, radius)
            },
        })
        .collect();
    Contour { start, edges }
}

pub(in crate::Title::Prompts::Playstation) fn triangle_corners(middle: Twips, width: f64) -> [Twips; 3] {
    let height = width * TRIANGLE_HEIGHT;
    let [x, y] = [middle[0], middle[1] - height * TRIANGLE_RAISE];
    [
        [x, y - height / 2.0],
        [x + width / 2.0, y + height / 2.0],
        [x - width / 2.0, y + height / 2.0],
    ]
}

pub(in crate::Title::Prompts::Playstation) fn inset(corners: [Twips; 3], by: f64) -> [Twips; 3] {
    let length = |a: Twips, b: Twips| (a[0] - b[0]).hypot(a[1] - b[1]);
    let [a, b, c] = corners;
    let sides = [length(b, c), length(c, a), length(a, b)];
    let perimeter: f64 = sides.iter().sum();
    let centre = [0, 1].map(|axis| {
        sides
            .iter()
            .zip(corners)
            .map(|(side, corner)| side * corner[axis])
            .sum::<f64>()
            / perimeter
    });
    let inradius = turning(&corners).abs() / perimeter;
    let scale = (inradius - by) / inradius;
    corners.map(|corner| [0, 1].map(|axis| centre[axis] + (corner[axis] - centre[axis]) * scale))
}

pub(in crate::Title::Prompts::Playstation) fn symbol(symbol: Symbol, middle: Twips, disc: f64) -> Vec<Contour<Twips>> {
    let [size, stroke] = match symbol {
        Symbol::Cross => CROSS,
        Symbol::Circle => CIRCLE,
        Symbol::Square => SQUARE,
        Symbol::Triangle => TRIANGLE,
    }
    .map(|share| share * disc);
    let [x, y] = middle;
    match symbol {
        Symbol::Cross => {
            let half = stroke / 2.0;
            let reach = size * FRAC_1_SQRT_2 - half;
            let plus = [
                [half, reach],
                [half, half],
                [reach, half],
                [reach, -half],
                [half, -half],
                [half, -reach],
                [-half, -reach],
                [-half, -half],
                [-reach, -half],
                [-reach, half],
                [-half, half],
                [-half, reach],
            ];
            let turned =
                plus.map(|[u, v]| [x + (u - v) * FRAC_1_SQRT_2, y + (u + v) * FRAC_1_SQRT_2]);
            vec![polygon(&turned, true)]
        }
        Symbol::Circle => {
            let radius = size / 2.0;
            vec![
                circle(middle, radius, true),
                circle(middle, radius - stroke, false),
            ]
        }
        Symbol::Square => {
            let square = |half: f64| {
                [
                    [x - half, y - half],
                    [x + half, y - half],
                    [x + half, y + half],
                    [x - half, y + half],
                ]
            };
            vec![
                polygon(&square(size / 2.0), true),
                polygon(&square(size / 2.0 - stroke), false),
            ]
        }
        Symbol::Triangle => {
            let corners = triangle_corners(middle, size);
            vec![
                polygon(&corners, true),
                polygon(&inset(corners, stroke), false),
            ]
        }
    }
}

pub(in crate::Title::Prompts::Playstation) fn touchpad(middle: Twips, frame: f64) -> Contour<Twips> {
    touchpad_grown(middle, frame, 0.0)
}

pub(in crate::Title::Prompts::Playstation) fn touchpad_grown(middle: Twips, frame: f64, grow: f64) -> Contour<Twips> {
    let [x, y] = middle;
    let (top, bottom) = (
        y - frame * TOUCHPAD_HEIGHT / 2.0 - grow,
        y + frame * TOUCHPAD_HEIGHT / 2.0 + grow,
    );
    let (wide, narrow) = (
        frame * TOUCHPAD_TOP / 2.0 + grow,
        frame * TOUCHPAD_BOTTOM / 2.0 + grow,
    );
    let start = [x - wide, top];
    Contour {
        start,
        edges: vec![
            Edge::Line([x + wide, top]),
            Edge::Line([x + narrow, bottom]),
            Edge::Curve {
                control: [x, bottom + 2.0 * frame * TOUCHPAD_BOW],
                to: [x - narrow, bottom],
            },
            Edge::Line(start),
        ],
    }
}

pub(in crate::Title::Prompts::Playstation) fn reversed(contour: &Contour<Twips>) -> Contour<Twips> {
    let mut points = vec![contour.start];
    points.extend(contour.edges.iter().map(|edge| match *edge {
        Edge::Line(to) | Edge::Curve { to, .. } => to,
    }));
    let edges = contour
        .edges
        .iter()
        .enumerate()
        .rev()
        .map(|(index, edge)| match *edge {
            Edge::Line(_) => Edge::Line(points[index]),
            Edge::Curve { control, .. } => Edge::Curve {
                control,
                to: points[index],
            },
        })
        .collect();
    Contour {
        start: *points.last().unwrap_or(&contour.start),
        edges,
    }
}

pub(in crate::Title::Prompts::Playstation) fn ring(outline: Contour<Twips>, shrunk: &Contour<Twips>) -> Vec<Contour<Twips>> {
    vec![outline, reversed(shrunk)]
}

pub(in crate::Title::Prompts::Playstation) const TAG_RING: f64 = 0.09;

pub(in crate::Title::Prompts::Playstation) const TOUCHPAD_RING: f64 = 0.06;

pub(in crate::Title::Prompts::Playstation) fn rounded_box(middle: Twips, half: [f64; 2], radius: f64) -> Contour<Twips> {
    let [x, y] = middle;
    let (left, right, top, bottom) = (x - half[0], x + half[0], y - half[1], y + half[1]);
    let corner = |control: Twips, to: Twips| Edge::Curve { control, to };
    let start = [left + radius, top];
    Contour {
        start,
        edges: vec![
            Edge::Line([right - radius, top]),
            corner([right, top], [right, top + radius]),
            Edge::Line([right, bottom - radius]),
            corner([right, bottom], [right - radius, bottom]),
            Edge::Line([left + radius, bottom]),
            corner([left, bottom], [left, bottom - radius]),
            Edge::Line([left, top + radius]),
            corner([left, top], start),
        ],
    }
}

pub(in crate::Title::Prompts::Playstation) fn options(middle: Twips, frame: f64) -> Vec<Contour<Twips>> {
    let [x, y] = middle;
    let [pill_width, pill_height] = OPTIONS_PILL.map(|share| share * frame);
    let [width, thickness, gap] = OPTIONS_LINES.map(|share| share * frame);
    let lines = 3.0 * thickness + 2.0 * gap;
    let top = y - (lines + OPTIONS_GAP * frame + pill_height) / 2.0;
    let mut contours: Vec<Contour<Twips>> = (0..3)
        .map(|index| {
            let upper = top + f64::from(index) * (thickness + gap);
            polygon(
                &[
                    [x - width / 2.0, upper],
                    [x + width / 2.0, upper],
                    [x + width / 2.0, upper + thickness],
                    [x - width / 2.0, upper + thickness],
                ],
                true,
            )
        })
        .collect();
    let pill_middle = [x, top + lines + OPTIONS_GAP * frame + pill_height / 2.0];
    contours.push(rounded_box(
        pill_middle,
        [pill_width / 2.0, pill_height / 2.0],
        pill_width / 2.0,
    ));
    contours
}

pub(in crate::Title::Prompts::Playstation) fn arrow(middle: Twips, frame: f64, direction: PadControl) -> Contour<Twips> {
    let (reach, half, gap) = (
        DPAD_REACH * frame,
        DPAD_WIDTH * frame / 2.0,
        DPAD_GAP * frame,
    );

    let up = [
        [-half, -reach],
        [half, -reach],
        [half, -gap - half],
        [0.0, -gap],
        [-half, -gap - half],
    ];
    let turn = |[u, v]: Twips| -> Twips {
        match direction {
            PadControl::Right => [-v, u],
            PadControl::Down => [-u, -v],
            PadControl::Left => [v, -u],
            _ => [u, v],
        }
    };
    let points = up.map(|point| {
        let [u, v] = turn(point);
        [middle[0] + u, middle[1] + v]
    });
    polygon(&points, true)
}

pub(in crate::Title::Prompts::Playstation) type Room = [f64; 4];

pub(in crate::Title::Prompts::Playstation) fn middle([left, top, right, bottom]: Room) -> Twips {
    [(left + right) / 2.0, (top + bottom) / 2.0]
}

pub(in crate::Title::Prompts::Playstation) fn set(text: &str, glyphs: &HashMap<char, Glyph>) -> Option<(Vec<Vec<Contour<EmPoint>>>, Room)> {
    let mut pen = 0.0;
    let mut characters = Vec::new();
    for character in text.chars() {
        let glyph = glyphs.get(&character)?;
        let place = |[x, y]: EmPoint| [x + pen, -y];
        characters.push(
            glyph
                .contours
                .iter()
                .map(|contour| contour.map(place))
                .collect::<Vec<_>>(),
        );
        pen += glyph.advance_ems;
    }
    let room = characters.iter().flatten().flat_map(Contour::points).fold(
        [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        |[l, t, r, b], [x, y]| [l.min(x), t.min(y), r.max(x), b.max(y)],
    );
    (room[2] > room[0] && room[3] > room[1]).then_some((characters, room))
}

pub(in crate::Title::Prompts::Playstation) fn lettering(
    text: &str,
    glyphs: &HashMap<char, Glyph>,
    room: Room,
) -> Option<Vec<Vec<Contour<Twips>>>> {
    let (characters, own) = set(text, glyphs)?;
    let scale =
        ((room[2] - room[0]) / (own[2] - own[0])).min((room[3] - room[1]) / (own[3] - own[1]));
    let (to, from) = (middle(room), middle(own));
    let place = |[x, y]: EmPoint| [to[0] + (x - from[0]) * scale, to[1] + (y - from[1]) * scale];
    Some(
        characters
            .iter()
            .map(|contours| contours.iter().map(|contour| contour.map(place)).collect())
            .collect(),
    )
}

#[expect(clippy::cast_possible_truncation, reason = "a position near one icon")]
pub(in crate::Title::Prompts::Playstation) fn rounded(contours: &[Contour<Twips>]) -> Vec<Contour> {
    contours
        .iter()
        .map(|contour| {
            contour.map(|[x, y]| Point {
                x: x.round() as i32,
                y: y.round() as i32,
            })
        })
        .collect()
}

pub(in crate::Title::Prompts::Playstation) fn tag(frame: Room, letters: f64, scale: f64) -> (Contour<Twips>, Room, Contour<Twips>) {
    let height = (letters * TAG_HEIGHT).min(frame[3] - frame[1]);
    let width = (height * TAG_WIDTH).min(frame[2] - frame[0]);
    let [width, height] = [width * scale, height * scale];
    let [x, y] = middle(frame);
    let corner = height * TAG_CORNER;
    let box_ = rounded_box([x, y], [width / 2.0, height / 2.0], corner);
    let band = height * TAG_RING;
    let shrunk = rounded_box(
        [x, y],
        [width / 2.0 - band, height / 2.0 - band],
        (corner - band).max(0.0),
    );
    let [w, h] = [
        width * TAG_LETTERING[0] / 2.0,
        height * TAG_LETTERING[1] / 2.0,
    ];
    (box_, [x - w, y - h, x + w, y + h], shrunk)
}

pub(in crate::Title::Prompts::Playstation) fn lightness([r, g, b, _]: [u8; 4]) -> f64 {
    0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b)
}

pub(in crate::Title::Prompts::Playstation) fn to_read_on(letters: [u8; 4], colours: &[[u8; 4]]) -> [u8; 4] {
    let apart = |colour: [u8; 4]| (lightness(colour) - lightness(letters)).abs();
    colours
        .iter()
        .copied()
        .max_by(|a, b| apart(*a).total_cmp(&apart(*b)))
        .unwrap_or(letters)
}

pub(in crate::Title::Prompts::Playstation) fn tag_fill(letters: [u8; 4], colours: &[[u8; 4]]) -> [u8; 4] {
    let fill = to_read_on(letters, colours);
    if (lightness(fill) - lightness(letters)).abs() >= READABLE {
        fill
    } else if lightness(letters) < 128.0 {
        [0xFF; 4]
    } else {
        [0, 0, 0, 0xFF]
    }
}

pub(in crate::Title::Prompts::Playstation) const READABLE: f64 = 96.0;

pub(in crate::Title::Prompts::Playstation) fn look(movie: &Movie, shape: u16) -> Option<(Room, [u8; 4])> {
    let look = movie.shape_look(shape)?;
    let room = [look.low.x, look.low.y, look.high.x, look.high.y].map(f64::from);
    (room[2] > room[0] && room[3] > room[1]).then_some((room, look.rgba?))
}
