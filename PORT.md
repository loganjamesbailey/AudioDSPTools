# Rust port

Partial port of nebulaaudio/AudioDSPTools onto the branch `rust-port`.
`main` and `dev` are unchanged. No pull request was opened. The license was
not changed. The GitHub repository was not deleted, archived, or rewritten.
The push itself went to Origin. Because mirror detach failed first, that
still-inbound mirror also created `rust-port` on GitHub at the same commit.

## Facts

| Item | Value | Label |
| --- | --- | --- |
| origin_url | https://origin.cursor.com/nebulaaudio/AudioDSPTools | VERIFIED |
| original_language | C++ (C++20 in `CMakeLists.txt`; the DSP sources are header-and-cpp) | VERIFIED |
| rust_status | Partial. The recursive linear filter core and the cubic resampler are Rust and tested. WAV loading, impulse responses, the noise gate, and the iPlug2 resampling container are still C++. | VERIFIED |
| license | MIT. Copyright (c) 2023 Steven Atkinson. See `LICENSE`. | VERIFIED |
| default branch | `main` | VERIFIED |
| visibility | private | VERIFIED |
| mirror before this branch | inbound from GitHub | VERIFIED |
| mirror detach | Failed. `origin repo mirror detach -R nebulaaudio/AudioDSPTools --yes` returned: "Your Origin token is not scoped for nebulaaudio/AudioDSPTools. This is a limit on the token, not on your account's access to the repository." A follow-up repository read still reported `mirror.status = inbound` and `visibility = private`. | VERIFIED |
| origin push | `rust-port` was pushed to Origin with a regular `git push` (no force). `main` on Origin is still `0827c6c2fc0deced568536142ea86f189e0b98a1`. | VERIFIED |
| github side effect | Detach had already failed, and the still-inbound mirror published `rust-port` on `loganjamesbailey/AudioDSPTools` at the same commit. No pull request was opened. `main` and `dev` on GitHub were not moved. The GitHub branch was not deleted or rewritten: those are also GitHub writes. No sync command toward GitHub was run. | VERIFIED |

## What was ported

The Rust crate `audio_dsp_tools` (repository root `Cargo.toml`) covers the DSP that does not need Eigen, WAV I/O, or the iPlug2/WDL sources:

- `Level`, `LowPass`, `HighPass`, `LowShelf`, `HighShelf`, and `Peaking` in `src/recursive_linear_filter.rs`, from `dsp/RecursiveLinearFilter.h`.
- `resample_cubic` in `src/resample.rs`, from `dsp/Resample.h`.

Sample type is `f64`, matching the default `DSP_SAMPLE` of `double`. Biquad coefficients follow the Audio EQ Cookbook formulas in the C++ sources. Copyright (c) 2023 Steven Atkinson; the MIT permission notice is in each Rust source file and in `LICENSE`.

## What was not ported

- `dsp/wav.cpp` WAV loader. Critical parser bugs were fixed in the C++ instead.
- `dsp/ImpulseResponse.cpp`. It depends on Eigen (`Dependencies/eigen` is an uninitialized submodule) and on the WAV loader.
- `dsp/NoiseGate.cpp`. Critical empty-vector and zero-sample-rate bugs were fixed in the C++. The listener API still holds raw `Gain*`.
- `dsp/ResamplingContainer/` and `LanczosResampler.h`. Those files carry the iPlug2 license (see `REVIEW.md`). They were not copied into the MIT Rust crate.
- `tools/loadmodel.cpp` and `tools/benchmodel.cpp`.

## Behavioral differences in the Rust core

- Non-finite filter outputs become `0.0`. The C++ core now does the same (`std::isfinite` in `dsp/RecursiveLinearFilter.cpp`).
- A process call with no channels leaves filter state alone. The C++ `Process` path resets history when the channel count changes, including a change to zero.
- `set_params` rejects non-finite or non-positive sample rates and quality, non-finite frequency and gain, and non-finite coefficients. A rejected call keeps the previous coefficients.
- Returned audio is an owned `Vec`. The C++ API returns pointers into storage that the next call overwrites.
- Cubic resampling of an empty or one-sample buffer returns an empty `Vec` instead of wrapping a `size_t` length. The C++ header now returns early in that case too.
- `resample_cubic` rejects a rate ratio whose output would exceed 2^24 frames or whose time step would not advance. The C++ function has no such cap.

## C++ fixes on this branch

These stay under the original MIT license. They are described with file and line in `REVIEW.md`.

- 32-bit signed PCM samples were scaled by a negative constant because `1 << 31` is not representable as a signed 32-bit int.
- Short WAV reads no longer return uninitialized stack memory.
- `ResampleCubic` no longer indexes off an empty input.
- An empty impulse response no longer sets the history length to `SIZE_MAX`.
- A failed IR load no longer leaves `mRawAudioSampleRate` uninitialized, and the failure is written to stderr instead of a discarded string.
- Filter output clears infinities as well as NaNs.
- The noise-gate gain stage no longer indexes an empty reduction vector, and the trigger refuses a non-positive sample rate.

## Tests

```text
cargo test --offline
```

Run from the repository root. The C++ tools target was not rebuilt: `Dependencies/eigen` is not checked out, and `dsp/ImpulseResponse.cpp` includes Eigen. `dsp/wav.cpp`, `dsp/dsp.cpp`, `dsp/NoiseGate.cpp`, and `dsp/RecursiveLinearFilter.cpp` were compiled with g++. Small drivers checked the infinity guard, the empty noise-gate call, the zero sample-rate throw, and empty-input resampling.

## Not done

No deploy, DNS change, or spend. The repository was not made public.
No GitHub pull request, delete, archive, or history rewrite was performed.
The inbound mirror did create the `rust-port` branch on GitHub; see the facts table.
