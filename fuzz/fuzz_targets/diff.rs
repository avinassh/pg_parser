//! Differential fuzzing against the vanilla oracle. The oracle is C code
//! that longjmps on errors, so run it out of process (fork per input, or a
//! persistent helper process) rather than in the fuzzer's address space.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let _ = data;
    // TODO(M3): compare L0-L3 with pg-oracle via a helper process; minimise
    // and save every difference into the fuzz corpus tier of pg-difftest.
});
