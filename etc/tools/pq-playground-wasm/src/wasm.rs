//! Wasm exports: a JSON request and response interface over [`Playground`], documented in the crate
//! README. Exported functions are bare `extern "C"` functions because that is what Wasm exports are.

use core::{cell::RefCell, mem};

use crate::Playground;

thread_local! {
    static PLAYGROUND: RefCell<Playground> = RefCell::new(Playground::default());
}

/// The module never draws randomness: seeds come from the page's `crypto.getRandomValues`.
const fn no_randomness(_: &mut [u8]) -> Result<(), getrandom_02::Error> {
    Err(getrandom_02::Error::UNSUPPORTED)
}
getrandom_02::register_custom_getrandom!(no_randomness);

#[unsafe(no_mangle)]
extern "C" fn playground_alloc(len: usize) -> *mut u8 {
    mem::ManuallyDrop::new(Vec::<u8>::with_capacity(len)).as_mut_ptr()
}

/// # Safety
/// `ptr` and `len` must come from a `playground_call` response that was not freed yet.
#[unsafe(no_mangle)]
unsafe extern "C" fn playground_free(ptr: *mut u8, len: usize) {
    // SAFETY: the response was a boxed slice of exactly `len` bytes leaked by `playground_call`.
    drop(unsafe { Vec::from_raw_parts(ptr, len, len) });
}

/// # Safety
/// `ptr` must come from `playground_alloc(len)` and hold `len` initialized bytes; it is freed here.
#[unsafe(no_mangle)]
unsafe extern "C" fn playground_call(ptr: *mut u8, len: usize) -> u64 {
    // SAFETY: `playground_alloc(len)` leaked a vector of capacity `len`, which the caller filled.
    let request = unsafe { Vec::from_raw_parts(ptr, len, len) };
    let response = core::str::from_utf8(&request).map_or_else(
        |_| r#"{"error":"request is not UTF-8"}"#.to_owned(),
        |request| PLAYGROUND.with(|playground| playground.borrow_mut().handle_json(request)),
    );
    let response = mem::ManuallyDrop::new(response.into_bytes().into_boxed_slice());
    ((response.as_ptr() as u64) << 32) | response.len() as u64
}
