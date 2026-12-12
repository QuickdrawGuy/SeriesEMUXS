use super::*;

pub fn status() -> String {
    if strength() <= 0.0 {
        return crate::System::I18n::text("status.sharpen_off").to_owned();
    }
    if let Some(why) = GIVEN_UP.get() {
        return crate::System::I18n::format("status.sharpen_nis_failed", &[why]);
    }
    match crate::Graphics::Dlss::upscaler() {
        crate::Graphics::Dlss::DLSS if LAST_DLSS.load(Relaxed) != 0 => {
            let mode = if HDR.load(Relaxed) {
                crate::System::I18n::text("status.sharpen_mode_hdr")
            } else {
                "SDR"
            };
            crate::System::I18n::format("status.sharpen_nis_mode", &[&mode])
        }
        crate::Graphics::Dlss::DLSS => crate::System::I18n::text("status.sharpen_nis").to_owned(),
        crate::Graphics::Dlss::FSR => crate::System::I18n::text("status.sharpen_fsr").to_owned(),
        _ => crate::System::I18n::text("status.sharpen_title_unsupported").to_owned(),
    }
}

#[cfg(test)]
pub(in crate::Graphics::Presentation::Sharpen) mod Tests {
    use super::*;

    #[test]
    fn parse_semu_nis_sharpen_values() {
        assert_eq!(parse_strength(None), 0.0);
        assert_eq!(parse_strength(Some("")), 0.0);
        assert_eq!(parse_strength(Some("0")), 0.0);
        assert_eq!(parse_strength(Some("off")), 0.0);
        assert_eq!(parse_strength(Some("FALSE")), 0.0);
        assert_eq!(parse_strength(Some("-0.5")), 0.0);
        assert_eq!(parse_strength(Some("NaN")), 0.0);
        assert_eq!(parse_strength(Some("inf")), 0.0);
        assert!((parse_strength(Some("0.35")) - 0.35).abs() < 1e-6);
        assert_eq!(parse_strength(Some("1.0")), 1.0);
        assert_eq!(parse_strength(Some("2.0")), 1.0);
    }

    #[test]
    fn config_hdr_vs_sdr_and_zero_dim_guard() {
        let hdr_cfg = config(0.5, 2560, 1440, true);
        let sdr_cfg = config(0.5, 2560, 1440, false);
        assert!((hdr_cfg.detect_thres - 32.0 / 1024.0).abs() < 1e-6);
        assert!((sdr_cfg.detect_thres - 64.0 / 1024.0).abs() < 1e-6);
        assert!(hdr_cfg.sharp_strength_scale > sdr_cfg.sharp_strength_scale);
        let zero = config(0.5, 0, 0, false);
        assert!(zero.src_norm[0].is_finite() && zero.dst_norm[1].is_finite());
    }
}
