#[cfg(test)]
use super::*;
#[cfg(test)]
pub(in crate::Runtime::MapMouse) mod Tests {
    use super::*;

    #[test]
    fn a_short_press_is_no_drag() {
        let mut ui = Ui::new();
        ui.lmb = Some(Held {
            origin: (100, 100),
            last: (100, 100),
            last_norm: [0.5, 0.5],
            dragged: false,
        });
        assert_eq!(ui.moved(102, 102, [0.5, 0.5]), None);
        assert!(!ui.lmb.unwrap().dragged);
    }

    #[test]
    fn a_long_move_drags_from_the_origin_then_steps() {
        let mut ui = Ui::new();
        ui.lmb = Some(Held {
            origin: (100, 100),
            last: (100, 100),
            last_norm: [0.1, 0.1],
            dragged: false,
        });
        assert_eq!(ui.moved(105, 100, [0.2, 0.1]), Some((5, 0, [0.1, 0.1])));
        assert_eq!(ui.moved(107, 103, [0.3, 0.2]), Some((2, 3, [0.2, 0.1])));
    }

    #[test]
    fn the_drag_turns_with_the_map() {
        let d = map_drag_world_delta(10, 0, 0.0, 1.0, 1.0, false);
        assert!((d[0] + 10.0).abs() < 1e-4 && d[1].abs() < 1e-4);
        let d = map_drag_world_delta(10, 0, 90.0, 1.0, 1.0, false);
        assert!(d[0].abs() < 1e-3 && (d[1] - 10.0).abs() < 1e-3);
    }
}
