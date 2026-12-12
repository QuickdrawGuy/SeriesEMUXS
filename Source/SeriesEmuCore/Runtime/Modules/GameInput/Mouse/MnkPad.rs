use super::*;

pub(in crate::Runtime::Modules::GameInput) fn mnk_pad(keys: &[KeyState]) -> PadState {
    if !foreground_is_ours() || crate::Runtime::Settings::is_open() {
        clear_motion();
        return PadState::default();
    }
    let cfg = load_config();
    let mb = live_mouse_buttons();
    let on = |vk: u8| -> f32 { if input_held(keys, mb, vk) { 1.0 } else { 0.0 } };
    let on_any = |vks: &[u8]| -> f32 {
        if any_input_held(keys, mb, vks) {
            1.0
        } else {
            0.0
        }
    };

    let mut buttons = cfg
        .buttons
        .iter()
        .filter(|(vk, _)| on(*vk) != 0.0)
        .fold(0u32, |all, (_, bit)| all | bit);

    if !cfg.explicit_mouse_binds {
        if mb & MB_MIDDLE != 0 {
            buttons |= RIGHT_STICK;
        }
        if mb & MB_X1 != 0 {
            buttons |= LEFT_SHOULDER;
        }
        if mb & MB_X2 != 0 {
            buttons |= RIGHT_SHOULDER;
        }
    }

    let wheel = WHEEL_ACCUM.swap(0, Ordering::Relaxed);
    if wheel > 0 {
        buttons |= LEFT;
    } else if wheel < 0 {
        buttons |= RIGHT;
    }

    let mut left_trigger = if cfg.explicit_mouse_binds {
        on_any(&cfg.left_trigger_vks)
    } else if mb & MB_RIGHT != 0 {
        1.0
    } else {
        on_any(&cfg.left_trigger_vks)
    };
    let mut right_trigger = if cfg.explicit_mouse_binds {
        on_any(&cfg.right_trigger_vks)
    } else if mb & MB_LEFT != 0 {
        1.0
    } else {
        on_any(&cfg.right_trigger_vks)
    };

    let map = crate::Runtime::MapMouse::pad();
    for (pressed, bit) in [
        (map.a, A),
        (map.b, B),
        (map.x, X),
        (map.left_shoulder, LEFT_SHOULDER),
        (map.right_shoulder, RIGHT_SHOULDER),
    ] {
        if pressed {
            buttons |= bit;
        }
    }
    if map.left_trigger {
        left_trigger = 1.0;
    }
    if map.right_trigger {
        right_trigger = 1.0;
    }

    let dx = RAW_DX.swap(0, Ordering::Relaxed) as f32;
    let dy = RAW_DY.swap(0, Ordering::Relaxed) as f32;
    let sens = f32::from_bits(SENS_BITS.load(Ordering::Relaxed)).max(0.005);
    let use_bindings_scale = USE_BINDINGS_SCALE.load(Ordering::Relaxed);
    let (mut rx, mut ry) =
        if crate::Runtime::MouseHook::camera_live() || crate::Runtime::MapMouse::is_map_active() {
            (0.0, 0.0)
        } else {
            smooth_mouse_stick(
                dx,
                dy,
                sens,
                use_bindings_scale,
                INVERT_Y.load(Ordering::Relaxed),
            )
        };

    if !VEHICLE_AUTO_CENTER.load(Ordering::Relaxed) && rx.abs() < 0.02 && ry.abs() < 0.02 {}

    if rx == 0.0 {
        rx = on(b'L') - on(b'J');
    }
    if ry == 0.0 {
        ry = on(b'I') - on(b'K');
    }

    PadState {
        buttons,
        left_trigger,
        right_trigger,
        left_x: on_any(&cfg.move_right) - on_any(&cfg.move_left),
        left_y: on_any(&cfg.move_up) - on_any(&cfg.move_down),
        right_x: rx,
        right_y: ry,
    }
}
