//! Raw bindings to `csrc/oracle.h`. The only module in the workspace that
//! may use `unsafe`.
//!
//! TODO(M1): declare the structs `#[repr(C)]` exactly as in oracle.h and the
//! `extern "C"` functions; keep every `unsafe` block small and commented
//! with why it is sound (who owns the memory, who frees it).
