use super::*;

pub(in crate::Title::Prompts::Playstation) fn redrawn(
    movie: &Movie,
    redraw: Redraw,
    shapes: &[u16],
    glyphs: &HashMap<char, Glyph>,
    stick_disc: Option<f64>,
) -> Option<Vec<ShapeBody>> {
    let [back, .., front] = *shapes else {
        return None;
    };
    let (frame, frame_rgba) = look(movie, back)?;
    let (room, rgba) = look(movie, front)?;
    let drawn = |contours: &[Contour<Twips>]| Gfx::shape(front, rgba, &rounded(contours));

    let disc = (room[3] - room[1]) / LETTER_IN_DISC;
    let across = (frame[2] - frame[0]).min(frame[3] - frame[1]);

    let between = || {
        shapes[1..shapes.len() - 1]
            .iter()
            .map(|&shape| Gfx::shape(shape, rgba, &[]))
    };
    Some(match redraw {
        Redraw::Face(face) => vec![drawn(&symbol(face, middle(frame), disc))?],
        Redraw::Stick(text) => {
            let [x, y] = CELL_MIDDLE;
            let disc = stick_disc.unwrap_or(across);
            let [width, height] = STICK_LETTERING.map(|share| share * disc / 2.0);
            let room = [x - width, y - height, x + width, y + height];
            let mut bodies = vec![
                Gfx::shape(
                    back,
                    frame_rgba,
                    &rounded(&[circle([x, y], disc / 2.0, true)]),
                )?,
                drawn(&lettering(text, glyphs, room)?.concat())?,
            ];
            bodies.extend(between().collect::<Option<Vec<_>>>()?);
            bodies
        }
        Redraw::Touchpad => {
            let silhouette = touchpad(middle(frame), across);
            let shrunk = touchpad_grown(middle(frame), across, -across * TOUCHPAD_RING);
            let outline = ring(silhouette.clone(), &shrunk);
            let mut bodies = vec![Gfx::shape(back, frame_rgba, &rounded(&[silhouette]))?];
            bodies.extend(between().collect::<Option<Vec<_>>>()?);
            bodies.push(Gfx::shape(front, rgba, &rounded(&outline))?);
            bodies
        }
        Redraw::Options => {
            let button = options(middle(frame), across);
            let mut bodies = vec![Gfx::shape(back, frame_rgba, &rounded(&button))?];
            bodies.extend(between().collect::<Option<Vec<_>>>()?);
            bodies.push(Gfx::shape(front, rgba, &[])?);
            bodies
        }
        Redraw::Dpad(pressed) => {
            let directions = [
                PadControl::Up,
                PadControl::Right,
                PadControl::Down,
                PadControl::Left,
            ];
            let arrows = |on: bool| -> Vec<Contour<Twips>> {
                directions
                    .into_iter()
                    .filter(|direction| pressed.contains(direction) == on)
                    .map(|direction| arrow(CELL_MIDDLE, f64::from(CELL_TWIPS), direction))
                    .collect()
            };
            let mut bodies = vec![Gfx::shape(back, DPAD_IDLE, &rounded(&arrows(false)))?];
            bodies.extend(between().collect::<Option<Vec<_>>>()?);
            bodies.push(Gfx::shape(front, DPAD_PRESSED, &rounded(&arrows(true)))?);
            bodies
        }
        Redraw::Bumper(text) => {
            let (tag, room, shrunk) = tag(frame, room[3] - room[1], BUMPER_TAG);
            let outline = ring(tag.clone(), &shrunk);
            let mut bodies = vec![
                Gfx::shape(back, frame_rgba, &rounded(&[tag]))?,
                drawn(&lettering(text, glyphs, room)?.concat())?,
            ];

            let mut spare = shapes[1..shapes.len() - 1].iter();
            if let Some(&shape) = spare.next() {
                bodies.push(Gfx::shape(shape, rgba, &rounded(&outline))?);
            }
            bodies.extend(
                spare
                    .map(|&shape| Gfx::shape(shape, rgba, &[]))
                    .collect::<Option<Vec<_>>>()?,
            );
            bodies
        }
        Redraw::Trigger(text) => {
            let [.., _, next, _] = *shapes else {
                return None;
            };
            let (other, other_rgba) = look(movie, next)?;
            let mut pair = [(next, other, other_rgba), (front, room, rgba)];
            pair.sort_by(|a, b| middle(a.1)[0].total_cmp(&middle(b.1)[0]));
            let letters = other[3].max(room[3]) - other[1].min(room[1]);
            let (tag, room, shrunk) = tag(frame, letters, 1.0);
            let [first, second] = <[_; 2]>::try_from(lettering(text, glyphs, room)?).ok()?;
            let [(left, _, left_rgba), (right, _, right_rgba)] = pair;

            let rest = &shapes[1..shapes.len() - 2];
            let mut bodies = match rest.first() {
                Some(&body) => {
                    let body_rgba = look(movie, body).map_or(frame_rgba, |(_, rgba)| rgba);
                    let fill = tag_fill(left_rgba, &[body_rgba, frame_rgba]);
                    let edge = if fill == frame_rgba {
                        body_rgba
                    } else {
                        frame_rgba
                    };
                    vec![
                        Gfx::shape(back, edge, &rounded(&[tag]))?,
                        Gfx::shape(body, fill, &rounded(&[shrunk]))?,
                    ]
                }
                None => vec![Gfx::shape(
                    back,
                    tag_fill(left_rgba, &[frame_rgba]),
                    &rounded(&[tag]),
                )?],
            };
            bodies.push(Gfx::shape(left, left_rgba, &rounded(&first))?);
            bodies.push(Gfx::shape(right, right_rgba, &rounded(&second))?);
            bodies.extend(
                rest.iter()
                    .skip(1)
                    .map(|&shape| Gfx::shape(shape, rgba, &[]))
                    .collect::<Option<Vec<_>>>()?,
            );
            bodies
        }
    })
}

#[cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "only the Windows hook draws the symbols")
)]
pub(crate) fn playstation(
    movie: &[u8],
    glyph: &dyn Fn(char) -> Option<Glyph>,
) -> Result<Vec<u8>, Refusal> {
    let Icons { movie, icons } = read_icons(movie)?;
    let glyphs: HashMap<char, Glyph> = "LR123"
        .chars()
        .filter_map(|character| Some((character, glyph(character)?)))
        .collect();

    let stick_disc = icons
        .iter()
        .find(|(number, _)| {
            controls(*number).is_some_and(|controls| {
                controls.len() == 4 && controls.contains(&PadControl::LeftStickUp)
            })
        })
        .and_then(|(_, shapes)| look(&movie, *shapes.first()?))
        .map(|(room, _)| (room[2] - room[0]).min(room[3] - room[1]));
    let bodies: Vec<ShapeBody> = icons
        .iter()
        .filter_map(|(number, shapes)| {
            let redraw = redraw(controls(*number)?)?;

            let colour = |shape: Option<&u16>| {
                shape
                    .and_then(|&shape| look(&movie, shape))
                    .map(|(_, rgba)| rgba)
            };
            tracing::info!(
                icon = number,
                ?redraw,
                shapes = shapes.len(),
                back = ?colour(shapes.first()),
                front = ?colour(shapes.last()),
                "prompts: PlayStation icon"
            );
            redrawn(&movie, redraw, shapes, &glyphs, stick_disc)
        })
        .flatten()
        .collect();
    if bodies.is_empty() {
        return Err(Refusal::NothingDrawn);
    }
    movie.replace_shapes(&bodies).ok_or(Refusal::Unreadable)
}
