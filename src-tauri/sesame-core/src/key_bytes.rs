use std::fmt;
use std::hint::black_box;
use std::ops::{Deref, DerefMut};

use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{util::fill_secret, VaultResult};

const CLEARED_WORDS: usize = 32 * 1024 / size_of::<usize>();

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

struct ClearOnDrop;

impl Drop for ClearOnDrop {
    fn drop(&mut self) {
        clear_stack_below();
    }
}

#[inline(never)]
pub fn with_cleared_stack<T>(operation: impl FnOnce() -> T) -> T {
    let _clear = ClearOnDrop;
    run(operation)
}

#[inline(never)]
fn run<T>(operation: impl FnOnce() -> T) -> T {
    operation()
}

#[inline(never)]
fn clear_stack_below() {
    let mut words = [0_usize; CLEARED_WORDS];
    words.zeroize();
    black_box(&words);
}
