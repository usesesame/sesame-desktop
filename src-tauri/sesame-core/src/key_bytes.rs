use std::fmt;
use std::hint::black_box;
use std::ops::{Deref, DerefMut};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{util::fill_secret, VaultResult};

pub const CLEARED_STACK_BYTES: usize = 64 * 1024;
pub const CLEARED_PACKAGE_STACK_BYTES: usize = 192 * 1024;
const WORD_BYTES: usize = size_of::<usize>();

pub struct KeyBytes(Box<[u8; 32]>);

impl KeyBytes {
    pub fn zeroed() -> Self {
        Self(Box::new([0; 32]))
    }

    pub fn random() -> VaultResult<Self> {
        let mut key = Self::zeroed();
        fill_secret(&mut *key)?;
        Ok(key)
    }

    pub fn copy_of(bytes: &[u8; 32]) -> Self {
        let mut key = Self::zeroed();
        key.copy_from_slice(bytes);
        key
    }

    pub fn from_slice(bytes: &[u8]) -> Option<Self> {
        bytes.try_into().ok().map(Self::copy_of)
    }
}

impl Deref for KeyBytes {
    type Target = [u8; 32];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for KeyBytes {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl fmt::Debug for KeyBytes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("KeyBytes")
    }
}

impl Zeroize for KeyBytes {
    fn zeroize(&mut self) {
        self.0.as_mut_slice().zeroize();
    }
}

impl Drop for KeyBytes {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl ZeroizeOnDrop for KeyBytes {}

pub fn with_cleared_stack<T>(operation: impl FnOnce() -> T) -> T {
    then_clear::<{ CLEARED_STACK_BYTES / WORD_BYTES }, T>(operation)
}

pub fn with_cleared_package_stack<T>(operation: impl FnOnce() -> T) -> T {
    then_clear::<{ CLEARED_PACKAGE_STACK_BYTES / WORD_BYTES }, T>(operation)
}

#[inline(never)]
fn then_clear<const WORDS: usize, T>(operation: impl FnOnce() -> T) -> T {
    let outcome = catch_unwind(AssertUnwindSafe(|| run(operation)));
    clear_stack_below::<WORDS>();
    outcome.unwrap_or_else(|failure| resume_unwind(failure))
}

#[inline(never)]
fn run<T>(operation: impl FnOnce() -> T) -> T {
    operation()
}

#[inline(never)]
fn clear_stack_below<const WORDS: usize>() {
    let mut words = [0_usize; WORDS];
    words.zeroize();
    black_box(&words);
}
