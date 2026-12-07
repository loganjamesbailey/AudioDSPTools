# Review

Findings on `rust-port`, ranked. Lines refer to this branch. "Fixed" means the repair is in the tree; "Open" means it is still present.

## Critical

- **Fixed.** `dsp/wav.cpp:478`. 32-bit integer PCM was scaled by `1.0 / (double)(1 << 31)`. On this g++ that shift is `-2147483648`, so the scale was `-4.65661287308e-10` and every 32-bit PCM sample changed sign. The divisor is now the positive constant `2147483648.0` (`+2^-31`). `dsp/wav.cpp` compiles. An end-to-end decode of a 32-bit WAV fixture was not run.

- **Fixed.** `dsp/wav.cpp:82`, `dsp/wav.cpp:89`, `dsp/wav.cpp:96`, `dsp/wav.cpp:440`. `ReadInt`, `ReadShort`, `ReadUnsignedShort`, and the 24-bit byte buffer were uninitialized when `ifstream::read` returned short. Those values were used as chunk sizes and sample bytes. They are now zero-initialized. Callers still do not treat a short read as `ERROR_INVALID_FILE`; see Medium.

- **Fixed.** `dsp/Resample.h:46`. For an empty vector, `inputs.size() - 1` wraps as `size_t` and the cubic loop indexes off the buffer. Inputs shorter than two samples now return before that subtraction. A driver confirmed an empty input leaves the output empty, and a same-rate ramp `{0,1,2,3,4,5}` yields `{1,2,3,4}`.

- **Fixed.** `dsp/ImpulseResponse.cpp:81`. After a successful load of an empty buffer, `mHistoryRequired = irLength - 1` wrapped to `SIZE_MAX`, and the next `Process` sized the history from that value. An empty IR now leaves the history length at 0 and returns. This file was not compiled here: `Dependencies/eigen` is missing, so the translation unit still includes Eigen.

## High

- **Fixed.** `dsp/RecursiveLinearFilter.cpp:61`. Only `isnan` was cleared, so one infinity stayed in the recursive history and every later sample was non-finite. The guard is now `std::isfinite`. A driver fed `+inf` through `Level` (gain 1): that sample became `0` and the next sample `0.5` was unchanged. A `LowPass` block containing infinity stayed finite. The Rust core does the same at `src/recursive_linear_filter.rs:174`.

- **Fixed.** `dsp/NoiseGate.cpp:167`. `Gain::Process` evaluated `mGainReductionDB[0]` whenever the "no channels but some frames" check was false. Zero channels and zero frames took that path and indexed an empty vector. The empty case now returns the prepared pointers, and a positive frame count with no channels still throws. A driver confirmed `(0, 0)` returns and `(0, 4)` throws.

- **Fixed.** `dsp/NoiseGate.cpp:40`. `Trigger` is constructed with `mSampleRate == 0` (`dsp/NoiseGate.cpp:27`). `Process` then divides by that rate (`dsp/NoiseGate.cpp:53`). A non-positive or non-finite rate now throws before the division. A driver confirmed the default object throws, and `SetSampleRate(48000)` processes 8 samples to finite values.

- **Fixed.** `dsp/ImpulseResponse.h:43`. `mRawAudioSampleRate` was not initialized when `wav::Load` failed before writing it, so `GetData()` could return an uninitialized rate. It is now `0.0` until a header or `IRData` supplies one. Not executed here (Eigen is absent). `dsp/ImpulseResponse.cpp:25` logs the load failure; the previous code wrote that message into a temporary stream and dropped it.

- **Open.** `dsp/ImpulseResponse.h:50`. `Eigen::VectorXf mWeight` is a member. `README.md:5` documents that this can be misaligned unless the build defines `EIGEN_MAX_ALIGN_BYTES=0` and `EIGEN_DONT_VECTORIZE`. Those macros are not set. They were not added: they turn off Eigen vectorization, and this checkout cannot compile the Eigen include to check the result.

- **Open.** `.gitmodules:1`. `Dependencies/eigen` is not populated in this clone (`url` is the GitLab Eigen repository). `dsp/ImpulseResponse.cpp` and `tools/CMakeLists.txt:9` need it. The GitHub Actions workflow checks out submodules; this working tree does not contain them. The full C++ tools build was not run.

- **Open.** `dsp/NoiseGate.h:98`. `AddListener` stores a raw `Gain*`. Destroying the `Gain` while the trigger still holds it is a use-after-free. The comment at `dsp/NoiseGate.h:100` notes the risk. The ownership model was left as it is; the noise gate was not ported.

- **Open.** `LICENSE:1` compared with `dsp/ResamplingContainer/ResamplingContainer.h:13` and `dsp/ResamplingContainer/Dependencies/LanczosResampler.h:6`. The repository license is the MIT text, Copyright (c) 2023 Steven Atkinson. The resampling container and Lanczos resampler carry the iPlug2 license notice and must keep it. This branch does not relicense either body of code. The Rust crate does not include those files.

## Medium

- **Open.** `dsp/RecursiveLinearFilter.cpp:29` and `dsp/RecursiveLinearFilter.cpp:69`. A call with zero channels still runs `_PrepareBuffers`, which drops per-channel history, and then stores cursors that were initialized to 0 because the channel loop never ran. `src/recursive_linear_filter.rs:135` treats an empty channel list as a no-op so a stray empty call does not wipe state.

- **Open.** `dsp/RecursiveLinearFilter.cpp:56`. `Level` uses output degree 0. `outputDegree - 1` is a `size_t` subtraction and wraps before it is assigned to a signed cursor. The sample loop does not index with that cursor when the degree is 0. The Rust cursor helper returns `-1` and does not index a zero-length history.

- **Open.** `dsp/wav.cpp:83`. After the zero-init fix, a short read still returns 0 and the parser continues. Chunk fields are also read as host-endian integers. This machine is little-endian, which matches WAV. Big-endian behavior was not tested.

- **Open.** `dsp/ImpulseResponse.cpp:54`. `Process` convolves channel 0 and copies that result to every other channel. `dsp/dsp.h:95` stores convolution history as `float` even when `DSP_SAMPLE` is `double`. Both are the existing mono, single-precision design.

- **Open.** `dsp/ImpulseResponse.cpp:91`. IR gain divides by `mSampleRate`. A zero or non-finite rate makes the weights non-finite. Not guarded.

- **Open.** `dsp/NoiseGate.cpp:53`. Open and close times are divisors. The defaults are non-zero (`dsp/NoiseGate.cpp:26`), but `SetParams` does not reject 0. That still produces a non-finite step.

- **Open.** `dsp/ResamplingContainer/ResamplingContainer.h:231`. When the next linear-interpolation sample is out of range, the code reads `inputs[chan][readPosInt - 1]`. At index 0 that is an out-of-range read. `LinearInterpolate` has no callers in this tree. The file was not ported.

- **Open.** `tools/CMakeLists.txt:17`. `target_compile_features`, warning flags, and the `tools` aggregate target apply to `benchmodel` only. `loadmodel` is a separate executable. The source glob on line 1 (`../dsp*.h`) does not match headers under `dsp/`.

- **Open.** `src/recursive_linear_filter.rs:134`. Each `process` call allocates its output. That is the wrong shape for a hard real-time audio callback. The C++ API writes into members allocated on channel or length changes. A caller-provided buffer was not added in this port.

- **Open.** `src/resample.rs:104`. Output longer than 16,777,216 frames is an error, so a hostile rate ratio cannot hang or allocate without bound. The C++ resampler does not have this limit.

## Low

- **Open.** `dsp/dsp.cpp:53`. Loop indices are signed `int` compared with `size_t`. g++ reports the same warning in `dsp/NoiseGate.cpp` and `dsp/RecursiveLinearFilter.cpp`. The code compiled.

- **Open.** `dsp/RecursiveLinearFilter.h:75`. Stray semicolon after `Level::SetParams`. g++ `-Wpedantic` warns.

- **Open.** `dsp/NoiseGate.cpp:31`. `signum` is unused.

- **Open.** `dsp/ResamplingContainer/ResamplingContainer.h:306`. `FallbackFunc` copies each output channel onto the matching input. Warmup calls it only after the output scratch is cleared, so the resampler is fed silence. The direction is the opposite of a normal process function.

- **Open.** `tools/loadmodel.cpp:45`. The input arrays are freed only on the success path. An exception from `Process` leaks them.
