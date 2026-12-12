use super::*;

fn make_desc(kind: u32, frames: u32, channels: u32, ir: &[f32]) -> StreamDesc {
    StreamDesc {
        kind,
        options: 0,
        frames,
        channels,
        ir_floats: ir.len() as u32,
        ir: if ir.is_empty() {
            std::ptr::null()
        } else {
            ir.as_ptr()
        },
    }
}

#[test]
fn convolution_bin_scale_and_gain_ramp() {
    let mut ir = vec![0.0f32; FFT_SIZE];
    ir[2 * 4] = 1.0;

    let desc = make_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &ir);
    let mut conv = ConvolutionState::from_desc(&desc).expect("mono 1024 convolution");

    let mut input = vec![0.0f32; BLOCK_SIZE];
    input[0] = 1.0;
    let mut output = vec![0.0f32; BLOCK_SIZE];

    conv.process(&input, &mut output, [0.25, 0.75]);

    for (i, &sample) in output.iter().enumerate() {
        let n = (BLOCK_SIZE + i) as f32;
        let gain = 0.25 + 0.5 * (i as f32 / BLOCK_SIZE as f32);
        let expected = 2.0
            * (2.0 * std::f32::consts::PI * 4.0 * n / FFT_SIZE as f32).cos()
            * IFFT_SCALE
            * gain;
        assert!(
            (sample - expected).abs() < 1e-5,
            "sample {i}: got {sample}, expected {expected}"
        );
    }
}

#[test]
fn ir_sentinel_skips_final_partition() {
    let mut ir = vec![0.0f32; 2 * FFT_SIZE];
    ir[FFT_SIZE] = f32::from_bits(IR_SENTINEL);
    ir[FFT_SIZE + 2 * 4] = 1.0;

    let desc = make_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &ir);
    let mut conv = ConvolutionState::from_desc(&desc).expect("1 valid partition remains");
    assert_eq!(conv.num_partitions, 1);

    let mut impulse = vec![0.0f32; BLOCK_SIZE];
    impulse[0] = 1.0;
    let zeros = vec![0.0f32; BLOCK_SIZE];
    let mut output = vec![1.0f32; BLOCK_SIZE];

    conv.process(&impulse, &mut output, [1.0, 1.0]);
    assert!(output.iter().all(|&s| s.abs() < 1e-6));

    conv.process(&zeros, &mut output, [1.0, 1.0]);
    assert!(output.iter().all(|&s| s.abs() < 1e-6));

    let mut only_sentinel = vec![0.0f32; FFT_SIZE];
    only_sentinel[0] = f32::from_bits(IR_SENTINEL);
    let empty_desc = make_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &only_sentinel);
    assert!(ConvolutionState::from_desc(&empty_desc).is_none());
}

#[test]
fn spectrum_ring_delays_by_partition() {
    let mut ir = vec![0.0f32; 2 * FFT_SIZE];
    ir[FFT_SIZE + 2 * 4] = 1.0;

    let desc = make_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &ir);
    let mut conv = ConvolutionState::from_desc(&desc).expect("2-partition convolution");

    let mut impulse = vec![0.0f32; BLOCK_SIZE];
    impulse[0] = 1.0;
    let zeros = vec![0.0f32; BLOCK_SIZE];
    let mut output = vec![0.0f32; BLOCK_SIZE];

    conv.process(&impulse, &mut output, [1.0, 1.0]);
    assert!(output.iter().all(|&s| s.abs() < 1e-6));

    conv.process(&zeros, &mut output, [1.0, 1.0]);
    for (i, &sample) in output.iter().enumerate() {
        let n = (BLOCK_SIZE + i) as f32;
        let expected =
            2.0 * (2.0 * std::f32::consts::PI * 4.0 * n / FFT_SIZE as f32).cos() * IFFT_SCALE;
        assert!(
            (sample - expected).abs() < 1e-5,
            "delayed sample {i}: got {sample}, expected {expected}"
        );
    }

    conv.process(&zeros, &mut output, [1.0, 1.0]);
    assert!(output.iter().all(|&s| s.abs() < 1e-6));
}

#[test]
fn unsupported_modes_output_silence_and_publish_completion() {
    let mut dsp_mem = vec![0u8; 0x1_0000];
    let mut dsp = std::ptr::null_mut();
    let hr = XDspConnectWithMaximumStreamLimit(
        dsp_mem.as_mut_ptr().cast(),
        dsp_mem.len() as u32,
        1,
        4,
        2,
        &mut dsp,
    );
    assert_eq!(hr, S_OK);
    assert!(!dsp.is_null());

    for (kind, channels) in [(CONVOLUTION, 2), (2, 1)] {
        let desc = make_desc(kind, BLOCK_SIZE as u32, channels, &[]);
        let mut status_ptr = std::ptr::null();
        let mut stream = std::ptr::null_mut();
        assert_eq!(XDspActivate(dsp, &desc, &mut status_ptr, &mut stream), S_OK);
        assert!(!status_ptr.is_null());
        assert!(!stream.is_null());

        let samples = BLOCK_SIZE * channels as usize;
        let input = vec![1.0f32; samples];
        let mut output = vec![1.0f32; samples];
        let cmd = Command {
            gains: [1.0, 1.0],
            input: input.as_ptr(),
            output: output.as_mut_ptr(),
            reserved: 0,
        };
        let mut ticket = 0u32;
        assert_eq!(XDspSubmitCommand(stream, &cmd, &mut ticket), S_OK);
        assert_eq!(ticket, 1);
        assert!(output.iter().all(|&s| s == 0.0));

        // SAFETY: `status_ptr` points to the stream's live status block until deactivation.
        let status = unsafe { &*status_ptr };
        assert_eq!(status.submitted, 1);
        assert_eq!(status.completed, 1);
        assert_eq!(status.result, S_OK);

        assert_eq!(XDspDeactivate(stream), S_OK);
    }

    assert_eq!(XDspDisconnect(dsp), S_OK);
}

#[test]
fn subnormal_input_hits_silent_bypass() {
    let mut ir = vec![0.0f32; FFT_SIZE];
    ir[2 * 4] = 1.0;

    let desc = make_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &ir);
    let mut conv = ConvolutionState::from_desc(&desc).expect("mono 1024 convolution");

    let mut subnormal = vec![f32::from_bits(1); BLOCK_SIZE];
    subnormal[17] = -1e-20;
    subnormal[33] = 1e-40;
    subnormal[64] = f32::NAN;
    let mut output = vec![1.0f32; BLOCK_SIZE];

    conv.process(&subnormal, &mut output, [1.0, 1.0]);
    assert!(output.iter().all(|&s| s == 0.0));
    assert!(!conv.x_nonzero[0], "subnormal block must bypass FFT ring");
    assert!(conv.quiet >= conv.num_partitions);

    let mut quiet_audible = vec![0.0f32; BLOCK_SIZE];
    quiet_audible[0] = 1e-12;
    conv.process(&quiet_audible, &mut output, [1.0, 1.0]);
    assert_eq!(conv.quiet, 0);
    assert!(conv.x_nonzero[0]);

    output.fill(1.0);
    conv.process(&subnormal, &mut output, [1.0, 1.0]);
    assert!(output.iter().all(|&s| s == 0.0));
    assert!(!conv.x_nonzero[0]);
    assert_eq!(conv.quiet, 1);
}
