use std::hint::black_box;
use std::mem::MaybeUninit;

const AREA_BYTES: usize = 512 * 1024;
const UNTOUCHED: u8 = 0xA5;
const BLOCK_BYTES: usize = 64;
const PAGE_PROBE_BYTES: usize = 8;
const VISIT_BYTES: usize = 1024;

pub struct StackLeftovers(Vec<u8>);

enum Pass<'a> {
    Paint,
    Read(&'a mut [u8]),
}

impl StackLeftovers {
    pub fn after(operation: impl FnOnce()) -> Self {
        let mut found = vec![0; AREA_BYTES];
        visit(Pass::Paint);
        run(operation);
        visit(Pass::Read(&mut found));
        Self(found)
    }

    pub fn contain_part_of(&self, secret: &[u8; 32]) -> bool {
        self.0
            .windows(16)
            .any(|window| window == &secret[..16] || window == &secret[16..])
    }

    pub fn depth(&self) -> usize {
        self.0
            .chunks(BLOCK_BYTES)
            .position(|block| {
                block.iter().filter(|byte| **byte != UNTOUCHED).count() > PAGE_PROBE_BYTES
            })
            .map_or(0, |index| self.0.len() - index * BLOCK_BYTES)
    }
}

#[inline(never)]
fn run(operation: impl FnOnce()) {
    let space_used_by_visit = [0_u8; VISIT_BYTES];
    black_box(&space_used_by_visit);
    operation();
    black_box(&space_used_by_visit);
}

#[inline(never)]
fn visit(pass: Pass) {
    let mut area = MaybeUninit::<[u8; AREA_BYTES]>::uninit();
    let start = black_box(area.as_mut_ptr()).cast::<u8>();
    match pass {
        Pass::Paint => {
            for index in 0..AREA_BYTES {
                unsafe { start.add(index).write_volatile(UNTOUCHED) };
            }
        }
        Pass::Read(found) => {
            for (index, byte) in found.iter_mut().enumerate() {
                *byte = unsafe { start.add(index).read_volatile() };
            }
        }
    }
}
