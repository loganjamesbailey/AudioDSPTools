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

//! Cubic resampling, ported from `dsp/Resample.h`.
//!
//! Samples are generated from the second input point up to, but not including,
//! the last input point. An empty or single-sample input yields no output.
//! The C++ template promotes the interpolation arithmetic to `double`; this
//! port exposes that `f64` path only.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResampleError {
    /// `t_output_start` must be >= 0, matching the C++ precondition.
    NegativeStart,
    /// Sample rates must be finite and strictly positive.
    InvalidSampleRate,
    /// The read index left the input span. The C++ code would read off the end.
    IndexOutOfRange,
    /// The rate ratio would not advance time, or the output would be enormous.
    OutputTooLong,
}

impl fmt::Display for ResampleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NegativeStart => write!(f, "resample start time must be non-negative"),
            Self::InvalidSampleRate => {
                write!(f, "sample rates must be finite and strictly positive")
            }
            Self::IndexOutOfRange => write!(f, "cubic resample read index left the input"),
            Self::OutputTooLong => write!(f, "cubic resample output would not terminate"),
        }
    }
}

impl std::error::Error for ResampleError {}

/// Cubic interpolation of four equispaced points at `x` in [-1, 2].
fn cubic_interpolation(p: [f64; 4], x: f64) -> f64 {
    p[1] + 0.5
        * x
        * (p[2] - p[0]
            + x * (2.0 * p[0] - 5.0 * p[1] + 4.0 * p[2] - p[3]
                + x * (3.0 * (p[1] - p[2]) + p[3] - p[0])))
}

/// Resample `inputs` from `original_sample_rate` to `desired_sample_rate`.
///
/// `t_output_start` is the location of the first output point relative to the
/// second input point, in seconds.
pub fn resample_cubic(
    inputs: &[f64],
    original_sample_rate: f64,
    desired_sample_rate: f64,
    t_output_start: f64,
) -> Result<Vec<f64>, ResampleError> {
    if t_output_start < 0.0 || !t_output_start.is_finite() {
        return Err(ResampleError::NegativeStart);
    }
    if !(original_sample_rate.is_finite()
        && desired_sample_rate.is_finite()
        && original_sample_rate > 0.0
        && desired_sample_rate > 0.0)
    {
        return Err(ResampleError::InvalidSampleRate);
    }
    // `size_t` subtraction in the C++ header wraps when `inputs` is empty and
    // the following loop reads off the buffer. Fewer than two points have no
    // interior span to interpolate.
    if inputs.len() < 2 {
        return Ok(Vec::new());
    }

    let time_increment = 1.0 / original_sample_rate;
    let resampled_time_increment = 1.0 / desired_sample_rate;
    let mut time = time_increment + t_output_start;
    let end_time_original = (inputs.len() - 1) as f64 * time_increment;
    // A tiny desired rate, or a rate so large that the increment underflows to
    // zero, would hang or try to allocate a huge buffer. 2^24 frames is enough
    // for the impulse responses this resampler was written to feed.
    let estimated = ((end_time_original - time) / resampled_time_increment).ceil();
    if !resampled_time_increment.is_finite()
        || resampled_time_increment <= 0.0
        || !estimated.is_finite()
        || estimated > 16_777_216.0
    {
        return Err(ResampleError::OutputTooLong);
    }
    let mut outputs = Vec::new();

    while time < end_time_original {
        let index_f = (time / time_increment).floor();
        if index_f < 0.0 || index_f > usize::MAX as f64 {
            return Err(ResampleError::IndexOutOfRange);
        }
        let index = index_f as usize;
        if index >= inputs.len() {
            return Err(ResampleError::IndexOutOfRange);
        }
        let time_difference = time - index as f64 * time_increment;
        let p = [
            if index == 0 {
                inputs[0]
            } else {
                inputs[index - 1]
            },
            inputs[index],
            if index + 1 >= inputs.len() {
                inputs[inputs.len() - 1]
            } else {
                inputs[index + 1]
            },
            if index + 2 >= inputs.len() {
                inputs[inputs.len() - 1]
            } else {
                inputs[index + 2]
            },
        ];
        outputs.push(cubic_interpolation(p, time_difference / time_increment));
        let next = time + resampled_time_increment;
        match next.partial_cmp(&time) {
            Some(std::cmp::Ordering::Greater) => time = next,
            _ => return Err(ResampleError::OutputTooLong),
        }
    }
    Ok(outputs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_rate_copies_interior_samples() {
        let inputs: Vec<f64> = (0..8).map(|i| i as f64).collect();
        let outputs = resample_cubic(&inputs, 48_000.0, 48_000.0, 0.0).unwrap();
        assert_eq!(outputs, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    }

    #[test]
    fn constant_and_linear_signals_are_preserved() {
        let constant = vec![0.25; 16];
        let flat = resample_cubic(&constant, 8_000.0, 8_000.0, 0.0).unwrap();
        assert!(flat.iter().all(|s| (*s - 0.25).abs() < 1e-12));

        let ramp: Vec<f64> = (0..32).map(|i| 0.5 * i as f64 - 3.0).collect();
        let same = resample_cubic(&ramp, 16_000.0, 16_000.0, 0.0).unwrap();
        for (i, sample) in same.iter().enumerate() {
            let expected = 0.5 * (i + 1) as f64 - 3.0;
            assert!((sample - expected).abs() < 1e-9, "{sample} vs {expected}");
        }

        let slower = resample_cubic(&ramp, 16_000.0, 8_000.0, 0.0).unwrap();
        assert!(slower.len() < same.len());
        for (i, sample) in slower.iter().enumerate() {
            let expected = 0.5 * (2 * i + 1) as f64 - 3.0;
            assert!((sample - expected).abs() < 1e-8, "{sample} vs {expected}");
        }
    }

    #[test]
    fn empty_and_short_inputs_do_not_panic() {
        assert!(resample_cubic(&[], 48_000.0, 48_000.0, 0.0)
            .unwrap()
            .is_empty());
        assert!(resample_cubic(&[1.0], 48_000.0, 44_100.0, 0.0)
            .unwrap()
            .is_empty());
        assert!(resample_cubic(&[1.0, 2.0], 48_000.0, 48_000.0, 0.0)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn rejects_bad_arguments() {
        assert_eq!(
            resample_cubic(&[0.0, 1.0, 2.0], 48_000.0, 48_000.0, -0.1),
            Err(ResampleError::NegativeStart)
        );
        assert_eq!(
            resample_cubic(&[0.0, 1.0, 2.0], 0.0, 48_000.0, 0.0),
            Err(ResampleError::InvalidSampleRate)
        );
        assert_eq!(
            resample_cubic(&[0.0, 1.0, 2.0], 48_000.0, f64::INFINITY, 0.0),
            Err(ResampleError::InvalidSampleRate)
        );
        let long_input = vec![0.0; 8];
        assert_eq!(
            resample_cubic(&long_input, 1.0, 1.0e9, 0.0),
            Err(ResampleError::OutputTooLong)
        );
    }

    #[test]
    fn non_integer_ratio_preserves_a_line_in_time() {
        let sample_rate = 48_000.0;
        let inputs: Vec<f64> = (0..64).map(|index| index as f64 / sample_rate).collect();
        let desired = 44_100.0;
        let outputs = resample_cubic(&inputs, sample_rate, desired, 0.0).unwrap();
        let mut time = 1.0 / sample_rate;
        let step = 1.0 / desired;
        let end = (inputs.len() - 1) as f64 / sample_rate;
        let mut expected = Vec::new();
        while time < end {
            expected.push(time);
            time += step;
        }
        assert_eq!(outputs.len(), expected.len());
        for (got, want) in outputs.iter().zip(expected) {
            assert!((got - want).abs() < 1e-9, "{got} vs {want}");
        }
    }
}
