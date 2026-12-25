use std::hint::black_box;
use std::mem::MaybeUninit;

const AREA_BYTES: usize = 512 * 1024;
const UNTOUCHED: u8 = 0xA5;

pub struct StackLeftovers(Vec<u8>);

impl StackLeftovers {
    pub fn after(operation: impl FnOnce()) -> Self {
        paint();
        run(operation);
        Self(read_back())
    }

    pub fn contain_part_of(&self, secret: &[u8; 32]) -> bool {
        self.0
            .windows(16)
            .any(|window| window == &secret[..16] || window == &secret[16..])
    }

    pub fn depth(&self) -> usize {
        self.0
            .iter()
            .position(|byte| *byte != UNTOUCHED)
            .map_or(0, |index| self.0.len() - index)
    }
}

#[inline(never)]
fn paint() {
    let mut area = [UNTOUCHED; AREA_BYTES];
    black_box(&mut area);
}

#[inline(never)]
fn run(operation: impl FnOnce()) {
    operation();
    black_box(());
}

#[inline(never)]
fn read_back() -> Vec<u8> {
    let mut area = MaybeUninit::<[u8; AREA_BYTES]>::uninit();
    let start = black_box(area.as_mut_ptr()).cast::<u8>();
    (0..AREA_BYTES)
        .map(|index| unsafe { start.add(index).read_volatile() })
        .collect()
}
