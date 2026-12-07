// Copyright (c) 2023 Steven Atkinson
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

//! Recursive linear filters ported from `dsp/RecursiveLinearFilter.h`.
//!
//! Biquad coefficients follow the [Audio EQ Cookbook](
//! https://webaudio.github.io/Audio-EQ-Cookbook/audio-eq-cookbook.html).
//! The sample type is `f64`, matching the default `DSP_SAMPLE` of `double`.
//!
//! # Deviations from the C++ implementation
//!
//! * Non-finite outputs are replaced with `0.0`. The C++ code only replaces
//!   NaN, so a single infinity stays in the recursive history and jams the filter.
//! * A call with zero channels leaves the recursive history and cursors alone.
//!   The C++ code assigns the cursors from locals that were initialized to 0.
//! * `set_params` rejects sample rates, frequencies, gains, or Q values that
//!   would produce non-finite coefficients, and it leaves the previous
//!   coefficients in place when it rejects a call.
//! * Returned buffers are owned. The C++ `Process` method returns pointers into
//!   storage that the next call overwrites.

use std::fmt;

/// Multiplicative gain. This is not decibels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LevelParams {
    pub gain: f64,
}

/// Cutoff for the one-pole low-pass and high-pass filters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OnePoleParams {
    pub sample_rate: f64,
    pub frequency: f64,
}

/// Shared controls for the low shelf, high shelf, and peaking filters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiquadParams {
    pub sample_rate: f64,
    pub frequency: f64,
    pub quality: f64,
    pub gain_db: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterError {
    /// Channels in one block did not all have the same number of frames.
    MismatchedFrameCounts,
    /// Sample rate was non-finite or not strictly positive.
    InvalidSampleRate,
    /// Frequency was non-finite.
    InvalidFrequency,
    /// Quality was non-finite or not strictly positive.
    InvalidQuality,
    /// Gain was non-finite.
    InvalidGain,
    /// The resulting coefficients were non-finite, or `a0` was zero.
    UnstableCoefficients,
}

impl fmt::Display for FilterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MismatchedFrameCounts => {
                write!(f, "every channel in a block must have the same length")
            }
            Self::InvalidSampleRate => write!(f, "sample rate must be finite and positive"),
            Self::InvalidFrequency => write!(f, "frequency must be finite"),
            Self::InvalidQuality => write!(f, "quality must be finite and positive"),
            Self::InvalidGain => write!(f, "gain must be finite"),
            Self::UnstableCoefficients => {
                write!(f, "filter coefficients were non-finite or a0 was zero")
            }
        }
    }
}

impl std::error::Error for FilterError {}

/// Direct-form recursive filter with a per-channel ring history.
///
/// `b[0]` multiplies the current input. `a[0]` is unused and stays zero; the
/// feedback terms are stored already negated so the sample loop only adds.
#[derive(Debug, Clone)]
struct DirectForm {
    b: Vec<f64>,
    a: Vec<f64>,
    x_hist: Vec<Vec<f64>>,
    y_hist: Vec<Vec<f64>>,
    x_cursor: i64,
    y_cursor: i64,
}

impl DirectForm {
    fn new(input_degree: usize, output_degree: usize) -> Self {
        Self {
            b: vec![0.0; input_degree],
            a: vec![0.0; output_degree],
            x_hist: Vec::new(),
            y_hist: Vec::new(),
            x_cursor: input_degree as i64,
            y_cursor: output_degree as i64,
        }
    }

    fn ensure_channels(&mut self, channels: usize) {
        if self.x_hist.len() == channels {
            return;
        }
        // Changing the channel count clears history. The cursors stay where
        // they are, matching `Base::_PrepareBuffers`.
        self.x_hist = vec![vec![0.0; self.b.len()]; channels];
        self.y_hist = vec![vec![0.0; self.a.len()]; channels];
    }

    fn process(&mut self, inputs: &[&[f64]]) -> Result<Vec<Vec<f64>>, FilterError> {
        if inputs.is_empty() {
            return Ok(Vec::new());
        }
        let frames = inputs[0].len();
        if inputs.iter().any(|channel| channel.len() != frames) {
            return Err(FilterError::MismatchedFrameCounts);
        }
        self.ensure_channels(inputs.len());

        let x_degree = self.b.len();
        let y_degree = self.a.len();
        let mut outputs = vec![vec![0.0; frames]; inputs.len()];
        let mut x_cursor = self.x_cursor;
        let mut y_cursor = self.y_cursor;

        for channel in 0..inputs.len() {
            x_cursor = self.x_cursor;
            y_cursor = self.y_cursor;
            for frame in 0..frames {
                let mut out = 0.0;
                x_cursor = step_cursor(x_cursor, x_degree);
                if x_degree > 0 {
                    let x_index = x_cursor as usize;
                    self.x_hist[channel][x_index] = inputs[channel][frame];
                    for tap in 0..x_degree {
                        let index = (x_index + tap) % x_degree;
                        out += self.b[tap] * self.x_hist[channel][index];
                    }
                }
                y_cursor = step_cursor(y_cursor, y_degree);
                if y_degree > 1 {
                    let y_index = y_cursor as usize;
                    for tap in 1..y_degree {
                        let index = (y_index + tap) % y_degree;
                        out += self.a[tap] * self.y_hist[channel][index];
                    }
                }
                // NaN and infinity both have to be dropped. Storing infinity
                // makes every later sample non-finite.
                if !out.is_finite() {
                    out = 0.0;
                }
                if y_degree >= 1 {
                    self.y_hist[channel][y_cursor as usize] = out;
                }
                outputs[channel][frame] = out;
            }
        }
        self.x_cursor = x_cursor;
        self.y_cursor = y_cursor;
        Ok(outputs)
    }
}

fn step_cursor(cursor: i64, degree: usize) -> i64 {
    if degree == 0 {
        // Output degree 0 (the level filter) has no history slot to wrap onto.
        return -1;
    }
    let next = cursor - 1;
    if next < 0 {
        degree as i64 - 1
    } else {
        next
    }
}

fn validate_rate_and_frequency(sample_rate: f64, frequency: f64) -> Result<(), FilterError> {
    if !sample_rate.is_finite() || sample_rate <= 0.0 {
        return Err(FilterError::InvalidSampleRate);
    }
    if !frequency.is_finite() {
        return Err(FilterError::InvalidFrequency);
    }
    Ok(())
}

/// Sample-by-sample gain. Coefficients start at 0, so the filter is silent
/// until [`Level::set_params`] succeeds.
#[derive(Debug, Clone)]
pub struct Level {
    form: DirectForm,
}

impl Default for Level {
    fn default() -> Self {
        Self::new()
    }
}

impl Level {
    pub fn new() -> Self {
        Self {
            form: DirectForm::new(1, 0),
        }
    }

    pub fn set_params(&mut self, params: LevelParams) -> Result<(), FilterError> {
        if !params.gain.is_finite() {
            return Err(FilterError::InvalidGain);
        }
        self.form.b[0] = params.gain;
        Ok(())
    }

    pub fn process(&mut self, inputs: &[&[f64]]) -> Result<Vec<Vec<f64>>, FilterError> {
        self.form.process(inputs)
    }
}

/// One-pole low-pass: `y[n] = alpha * x[n] + (1 - alpha) * y[n - 1]`.
#[derive(Debug, Clone)]
pub struct LowPass {
    form: DirectForm,
}

impl Default for LowPass {
    fn default() -> Self {
        Self::new()
    }
}

impl LowPass {
    pub fn new() -> Self {
        Self {
            form: DirectForm::new(1, 2),
        }
    }

    pub fn set_params(&mut self, params: OnePoleParams) -> Result<(), FilterError> {
        validate_rate_and_frequency(params.sample_rate, params.frequency)?;
        let alpha = low_pass_alpha(params.sample_rate, params.frequency);
        if !alpha.is_finite() {
            return Err(FilterError::UnstableCoefficients);
        }
        self.form.b[0] = alpha;
        self.form.a[0] = 0.0;
        self.form.a[1] = 1.0 - alpha;
        Ok(())
    }

    pub fn process(&mut self, inputs: &[&[f64]]) -> Result<Vec<Vec<f64>>, FilterError> {
        self.form.process(inputs)
    }
}

/// One-pole high-pass: `y[n] = alpha * y[n - 1] + alpha * (x[n] - x[n - 1])`.
#[derive(Debug, Clone)]
pub struct HighPass {
    form: DirectForm,
}

impl Default for HighPass {
    fn default() -> Self {
        Self::new()
    }
}

impl HighPass {
    pub fn new() -> Self {
        Self {
            form: DirectForm::new(2, 2),
        }
    }

    pub fn set_params(&mut self, params: OnePoleParams) -> Result<(), FilterError> {
        validate_rate_and_frequency(params.sample_rate, params.frequency)?;
        let alpha = high_pass_alpha(params.sample_rate, params.frequency);
        if !alpha.is_finite() {
            return Err(FilterError::UnstableCoefficients);
        }
        self.form.b[0] = alpha;
        self.form.b[1] = -alpha;
        self.form.a[0] = 0.0;
        self.form.a[1] = alpha;
        Ok(())
    }

    pub fn process(&mut self, inputs: &[&[f64]]) -> Result<Vec<Vec<f64>>, FilterError> {
        self.form.process(inputs)
    }
}

#[derive(Debug, Clone)]
struct Biquad {
    form: DirectForm,
}

impl Biquad {
    fn new() -> Self {
        Self {
            form: DirectForm::new(3, 3),
        }
    }

    fn assign_coefficients(
        &mut self,
        a0: f64,
        a1: f64,
        a2: f64,
        b0: f64,
        b1: f64,
        b2: f64,
    ) -> Result<(), FilterError> {
        if !a0.is_finite() || a0 == 0.0 {
            return Err(FilterError::UnstableCoefficients);
        }
        let b = [b0 / a0, b1 / a0, b2 / a0];
        let a = [0.0, -a1 / a0, -a2 / a0];
        if b.iter().chain(a.iter()).any(|coeff| !coeff.is_finite()) {
            return Err(FilterError::UnstableCoefficients);
        }
        self.form.b.copy_from_slice(&b);
        self.form.a.copy_from_slice(&a);
        Ok(())
    }

    fn process(&mut self, inputs: &[&[f64]]) -> Result<Vec<Vec<f64>>, FilterError> {
        self.form.process(inputs)
    }
}

fn biquad_terms(params: BiquadParams) -> Result<(f64, f64, f64, f64), FilterError> {
    validate_rate_and_frequency(params.sample_rate, params.frequency)?;
    if !params.quality.is_finite() || params.quality <= 0.0 {
        return Err(FilterError::InvalidQuality);
    }
    if !params.gain_db.is_finite() {
        return Err(FilterError::InvalidGain);
    }
    let amplitude = 10.0_f64.powf(params.gain_db / 40.0);
    let omega = std::f64::consts::PI * 2.0 * params.frequency / params.sample_rate;
    let alpha = omega.sin() / (2.0 * params.quality);
    let cos_w = omega.cos();
    if ![amplitude, omega, alpha, cos_w]
        .iter()
        .all(|term| term.is_finite())
    {
        return Err(FilterError::UnstableCoefficients);
    }
    Ok((amplitude, omega, alpha, cos_w))
}

/// Low shelving biquad.
#[derive(Debug, Clone)]
pub struct LowShelf {
    biquad: Biquad,
}

impl Default for LowShelf {
    fn default() -> Self {
        Self::new()
    }
}

impl LowShelf {
    pub fn new() -> Self {
        Self {
            biquad: Biquad::new(),
        }
    }

    pub fn set_params(&mut self, params: BiquadParams) -> Result<(), FilterError> {
        let (amplitude, _omega, alpha, cos_w) = biquad_terms(params)?;
        let ap = amplitude + 1.0;
        let am = amplitude - 1.0;
        let root = 2.0 * amplitude.sqrt() * alpha;
        let b0 = amplitude * (ap - am * cos_w + root);
        let b1 = 2.0 * amplitude * (am - ap * cos_w);
        let b2 = amplitude * (ap - am * cos_w - root);
        let a0 = ap + am * cos_w + root;
        let a1 = -2.0 * (am + ap * cos_w);
        let a2 = ap + am * cos_w - root;
        self.biquad.assign_coefficients(a0, a1, a2, b0, b1, b2)
    }

    pub fn process(&mut self, inputs: &[&[f64]]) -> Result<Vec<Vec<f64>>, FilterError> {
        self.biquad.process(inputs)
    }
}

/// Peaking biquad.
#[derive(Debug, Clone)]
pub struct Peaking {
    biquad: Biquad,
}

impl Default for Peaking {
    fn default() -> Self {
        Self::new()
    }
}

impl Peaking {
    pub fn new() -> Self {
        Self {
            biquad: Biquad::new(),
        }
    }

    pub fn set_params(&mut self, params: BiquadParams) -> Result<(), FilterError> {
        let (amplitude, _omega, alpha, cos_w) = biquad_terms(params)?;
        let b0 = 1.0 + alpha * amplitude;
        let b1 = -2.0 * cos_w;
        let b2 = 1.0 - alpha * amplitude;
        let a0 = 1.0 + alpha / amplitude;
        let a1 = -2.0 * cos_w;
        let a2 = 1.0 - alpha / amplitude;
        self.biquad.assign_coefficients(a0, a1, a2, b0, b1, b2)
    }

    pub fn process(&mut self, inputs: &[&[f64]]) -> Result<Vec<Vec<f64>>, FilterError> {
        self.biquad.process(inputs)
    }
}

/// High shelving biquad.
#[derive(Debug, Clone)]
pub struct HighShelf {
    biquad: Biquad,
}

impl Default for HighShelf {
    fn default() -> Self {
        Self::new()
    }
}

impl HighShelf {
    pub fn new() -> Self {
        Self {
            biquad: Biquad::new(),
        }
    }

    pub fn set_params(&mut self, params: BiquadParams) -> Result<(), FilterError> {
        let (amplitude, _omega, alpha, cos_w) = biquad_terms(params)?;
        let root = 2.0 * amplitude.sqrt() * alpha;
        let ap = amplitude + 1.0;
        let am = amplitude - 1.0;
        let b0 = amplitude * (ap + am * cos_w + root);
        let b1 = -2.0 * amplitude * (am + ap * cos_w);
        let b2 = amplitude * (ap + am * cos_w - root);
        let a0 = ap - am * cos_w + root;
        let a1 = 2.0 * (am - ap * cos_w);
        let a2 = ap - am * cos_w - root;
        self.biquad.assign_coefficients(a0, a1, a2, b0, b1, b2)
    }

    pub fn process(&mut self, inputs: &[&[f64]]) -> Result<Vec<Vec<f64>>, FilterError> {
        self.biquad.process(inputs)
    }
}

fn radians_per_sample(sample_rate: f64, frequency: f64) -> f64 {
    std::f64::consts::PI * 2.0 * frequency / sample_rate
}

fn low_pass_alpha(sample_rate: f64, frequency: f64) -> f64 {
    let angular = radians_per_sample(sample_rate, frequency);
    angular / (angular + 1.0)
}

fn high_pass_alpha(sample_rate: f64, frequency: f64) -> f64 {
    let angular = radians_per_sample(sample_rate, frequency);
    1.0 / (angular + 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: &[f64], expected: &[f64], tolerance: f64) {
        assert_eq!(actual.len(), expected.len());
        for (index, (got, want)) in actual.iter().zip(expected).enumerate() {
            assert!(
                (got - want).abs() <= tolerance,
                "sample {index}: {got} vs {want}"
            );
        }
    }

    fn reference_low_pass(input: &[f64], alpha: f64) -> Vec<f64> {
        let mut output = vec![0.0; input.len()];
        let mut previous = 0.0;
        for (index, sample) in input.iter().enumerate() {
            let current = alpha * sample + (1.0 - alpha) * previous;
            output[index] = current;
            previous = current;
        }
        output
    }

    fn reference_high_pass(input: &[f64], alpha: f64) -> Vec<f64> {
        let mut output = vec![0.0; input.len()];
        let mut previous_x = 0.0;
        let mut previous_y = 0.0;
        for (index, sample) in input.iter().enumerate() {
            let current = alpha * previous_y + alpha * (sample - previous_x);
            output[index] = current;
            previous_x = *sample;
            previous_y = current;
        }
        output
    }

    fn ramp(length: usize) -> Vec<f64> {
        (0..length)
            .map(|index| ((index * 17) % 100) as f64 / 100.0 - 0.4)
            .collect()
    }

    #[test]
    fn level_scales_each_channel_and_starts_silent() {
        let mut level = Level::new();
        let input = [0.5, -1.0, 0.25];
        let silent = level.process(&[&input]).unwrap();
        assert_eq!(silent, vec![vec![0.0, 0.0, 0.0]]);

        level.set_params(LevelParams { gain: 0.5 }).unwrap();
        let scaled = level.process(&[&input, &[-0.5, 1.0, 0.0]]).unwrap();
        assert_close(&scaled[0], &[0.25, -0.5, 0.125], 1e-12);
        assert_close(&scaled[1], &[-0.25, 0.5, 0.0], 1e-12);
    }

    #[test]
    fn one_pole_filters_match_their_difference_equations() {
        let params = OnePoleParams {
            sample_rate: 48_000.0,
            frequency: 1_000.0,
        };
        let input = ramp(64);
        let mut low_pass = LowPass::new();
        low_pass.set_params(params).unwrap();
        let low = low_pass.process(&[&input]).unwrap();
        assert_close(
            &low[0],
            &reference_low_pass(&input, low_pass_alpha(params.sample_rate, params.frequency)),
            1e-12,
        );

        let mut high_pass = HighPass::new();
        high_pass.set_params(params).unwrap();
        let high = high_pass.process(&[&input]).unwrap();
        assert_close(
            &high[0],
            &reference_high_pass(
                &input,
                high_pass_alpha(params.sample_rate, params.frequency),
            ),
            1e-12,
        );
    }

    #[test]
    fn split_blocks_match_one_block_and_channels_stay_independent() {
        let params = OnePoleParams {
            sample_rate: 44_100.0,
            frequency: 400.0,
        };
        let left = ramp(40);
        let right: Vec<f64> = left.iter().map(|sample| -sample * 0.3 + 0.05).collect();

        let mut together = LowPass::new();
        together.set_params(params).unwrap();
        let combined = together.process(&[&left, &right]).unwrap();

        let mut split = LowPass::new();
        split.set_params(params).unwrap();
        let first = split.process(&[&left[..15], &right[..15]]).unwrap();
        let second = split.process(&[&left[15..], &right[15..]]).unwrap();
        let mut joined_left = first[0].clone();
        joined_left.extend_from_slice(&second[0]);
        let mut joined_right = first[1].clone();
        joined_right.extend_from_slice(&second[1]);
        assert_close(&joined_left, &combined[0], 1e-12);
        assert_close(&joined_right, &combined[1], 1e-12);

        let mut only_left = LowPass::new();
        only_left.set_params(params).unwrap();
        let left_alone = only_left.process(&[&left]).unwrap();
        assert_close(&left_alone[0], &combined[0], 1e-12);
        assert!(combined[1].iter().any(|sample| sample.abs() > 1e-6));
    }

    #[test]
    fn zero_channel_call_preserves_low_pass_state() {
        let params = OnePoleParams {
            sample_rate: 48_000.0,
            frequency: 500.0,
        };
        let input = ramp(30);
        let mut continuous = LowPass::new();
        continuous.set_params(params).unwrap();
        let expected = continuous.process(&[&input]).unwrap();

        let mut paused = LowPass::new();
        paused.set_params(params).unwrap();
        let head = paused.process(&[&input[..10]]).unwrap();
        assert!(paused.process(&[]).unwrap().is_empty());
        let tail = paused.process(&[&input[10..]]).unwrap();
        let mut actual = head[0].clone();
        actual.extend_from_slice(&tail[0]);
        assert_close(&actual, &expected[0], 1e-12);
    }

    #[test]
    fn channel_count_change_clears_history() {
        let params = OnePoleParams {
            sample_rate: 48_000.0,
            frequency: 200.0,
        };
        let mut filter = LowPass::new();
        filter.set_params(params).unwrap();
        let warmup = vec![1.0; 20];
        filter.process(&[&warmup]).unwrap();

        let fresh_input = [1.0];
        let continued = filter.process(&[&fresh_input]).unwrap()[0][0];
        let alpha = low_pass_alpha(params.sample_rate, params.frequency);
        assert!((continued - alpha).abs() > 1e-3);

        let reset = filter.process(&[&fresh_input, &fresh_input]).unwrap();
        assert!((reset[0][0] - alpha).abs() < 1e-12);
        assert!((reset[1][0] - alpha).abs() < 1e-12);
    }

    #[test]
    fn rejected_params_keep_the_previous_coefficients() {
        let mut filter = LowPass::new();
        let ok = OnePoleParams {
            sample_rate: 48_000.0,
            frequency: 1_000.0,
        };
        filter.set_params(ok).unwrap();
        let input = ramp(16);
        let mut reference = LowPass::new();
        reference.set_params(ok).unwrap();
        let expected = reference.process(&[&input]).unwrap();

        assert_eq!(
            filter.set_params(OnePoleParams {
                sample_rate: 0.0,
                frequency: 1_000.0,
            }),
            Err(FilterError::InvalidSampleRate)
        );
        assert_eq!(
            filter.set_params(OnePoleParams {
                sample_rate: 48_000.0,
                frequency: f64::NAN,
            }),
            Err(FilterError::InvalidFrequency)
        );
        let actual = filter.process(&[&input]).unwrap();
        assert_close(&actual[0], &expected[0], 1e-12);
    }

    #[test]
    fn non_finite_samples_do_not_jam_the_filter() {
        let mut filter = Peaking::new();
        filter
            .set_params(BiquadParams {
                sample_rate: 48_000.0,
                frequency: 1_000.0,
                quality: 0.707,
                gain_db: 6.0,
            })
            .unwrap();
        let mut input = vec![0.2; 12];
        input[1] = f64::NAN;
        input[2] = f64::INFINITY;
        input[3] = f64::NEG_INFINITY;
        let output = filter.process(&[&input]).unwrap();
        assert!(output[0].iter().all(|sample| sample.is_finite()));
        let more = [0.2; 8];
        let tail = filter.process(&[&more]).unwrap();
        assert!(tail[0].iter().all(|sample| sample.is_finite()));
        assert!(tail[0].iter().any(|sample| sample.abs() > 1e-6));
    }

    #[test]
    fn zero_decibel_biquads_are_identity_and_shelves_face_the_right_way() {
        let tone = ramp(128);
        let flat = BiquadParams {
            sample_rate: 48_000.0,
            frequency: 1_000.0,
            quality: 0.707,
            gain_db: 0.0,
        };
        let mut low_identity = LowShelf::new();
        low_identity.set_params(flat).unwrap();
        assert_close(&low_identity.process(&[&tone]).unwrap()[0], &tone, 1e-9);
        let mut high_identity = HighShelf::new();
        high_identity.set_params(flat).unwrap();
        assert_close(&high_identity.process(&[&tone]).unwrap()[0], &tone, 1e-9);
        let mut peak_identity = Peaking::new();
        peak_identity.set_params(flat).unwrap();
        assert_close(&peak_identity.process(&[&tone]).unwrap()[0], &tone, 1e-9);

        let mut low_shelf = LowShelf::new();
        low_shelf
            .set_params(BiquadParams {
                sample_rate: 48_000.0,
                frequency: 200.0,
                quality: 0.707,
                gain_db: 6.0,
            })
            .unwrap();
        let dc = vec![1.0; 48_000];
        let low_tail = low_shelf.process(&[&dc]).unwrap()[0][47_000];
        let expected_boost = 10.0_f64.powf(6.0 / 20.0);
        assert!((low_tail - expected_boost).abs() < 1e-3);

        let mut high_shelf = HighShelf::new();
        high_shelf
            .set_params(BiquadParams {
                sample_rate: 48_000.0,
                frequency: 200.0,
                quality: 0.707,
                gain_db: 6.0,
            })
            .unwrap();
        let high_dc = high_shelf.process(&[&dc]).unwrap()[0][47_000];
        assert!((high_dc - 1.0).abs() < 1e-3);

        let mut peaking = Peaking::new();
        peaking
            .set_params(BiquadParams {
                sample_rate: 48_000.0,
                frequency: 1_000.0,
                quality: 1.5,
                gain_db: 6.0,
            })
            .unwrap();
        let sine: Vec<f64> = (0..48_000)
            .map(|index| (2.0 * std::f64::consts::PI * 1_000.0 * index as f64 / 48_000.0).sin())
            .collect();
        let filtered = peaking.process(&[&sine]).unwrap();
        let in_rms = rms(&sine[24_000..]);
        let out_rms = rms(&filtered[0][24_000..]);
        assert!((out_rms / in_rms - expected_boost).abs() < 0.02);
    }

    fn rms(samples: &[f64]) -> f64 {
        let energy = samples.iter().map(|sample| sample * sample).sum::<f64>();
        (energy / samples.len() as f64).sqrt()
    }

    #[test]
    fn mismatched_frames_and_bad_biquad_params_are_errors() {
        let mut level = Level::new();
        level.set_params(LevelParams { gain: 1.0 }).unwrap();
        assert_eq!(
            level.process(&[&[1.0, 2.0], &[1.0]]),
            Err(FilterError::MismatchedFrameCounts)
        );
        assert_eq!(
            level.set_params(LevelParams { gain: f64::NAN }),
            Err(FilterError::InvalidGain)
        );

        let mut peaking = Peaking::new();
        assert_eq!(
            peaking.set_params(BiquadParams {
                sample_rate: 48_000.0,
                frequency: 1_000.0,
                quality: 0.0,
                gain_db: 3.0,
            }),
            Err(FilterError::InvalidQuality)
        );
    }

    #[test]
    fn direct_form_matches_standard_biquad_difference_equation() {
        let params = BiquadParams {
            sample_rate: 48_000.0,
            frequency: 1_750.0,
            quality: 0.9,
            gain_db: -4.5,
        };
        let (b, a) = reference_peaking_coefficients(params);
        let input = ramp(256);
        let expected = reference_direct_form_i(&b, &a, &input);
        let mut peaking = Peaking::new();
        peaking.set_params(params).unwrap();
        let actual = peaking.process(&[&input]).unwrap();
        assert_close(&actual[0], &expected, 1e-9);
    }

    fn reference_peaking_coefficients(params: BiquadParams) -> ([f64; 3], [f64; 3]) {
        let amplitude = 10.0_f64.powf(params.gain_db / 40.0);
        let omega = 2.0 * std::f64::consts::PI * params.frequency / params.sample_rate;
        let alpha = omega.sin() / (2.0 * params.quality);
        let cos_w = omega.cos();
        let b0 = 1.0 + alpha * amplitude;
        let b1 = -2.0 * cos_w;
        let b2 = 1.0 - alpha * amplitude;
        let a0 = 1.0 + alpha / amplitude;
        let a1 = -2.0 * cos_w;
        let a2 = 1.0 - alpha / amplitude;
        ([b0 / a0, b1 / a0, b2 / a0], [1.0, a1 / a0, a2 / a0])
    }

    fn reference_direct_form_i(b: &[f64; 3], a: &[f64; 3], input: &[f64]) -> Vec<f64> {
        let mut output = vec![0.0; input.len()];
        let mut x1 = 0.0;
        let mut x2 = 0.0;
        let mut y1 = 0.0;
        let mut y2 = 0.0;
        for (index, sample) in input.iter().enumerate() {
            let current = b[0] * sample + b[1] * x1 + b[2] * x2 - a[1] * y1 - a[2] * y2;
            output[index] = current;
            x2 = x1;
            x1 = *sample;
            y2 = y1;
            y1 = current;
        }
        output
    }
}
