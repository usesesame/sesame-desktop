use super::board::{STEP, Sheet, Width};

const PASS_GAP: f32 = 1.;
const TILE_GAP: f32 = 0.625;
const SLIP_GAP: f32 = 0.5;
const SLIP: f32 = 2.75;
const TILE_HEAD: f32 = 3.875;
const TILE_LEAST: f32 = 6.;
const FEW_TILES: usize = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Face {
    Full,
    Snug,
    Chip,
}

impl Face {
    pub fn id(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Snug => "snug",
            Self::Chip => "chip",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Passes {
    pub columns: usize,
    pub rows: usize,
    pub face: Face,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Tiles {
    pub columns: usize,
    pub rows: usize,
    pub slim: bool,
    pub peeks: usize,
}

fn fit(room: f32, least: f32, gap: f32) -> usize {
    (((room + gap) / (least + gap)) as usize).max(1)
}

fn share(room: f32, among: usize, gap: f32) -> f32 {
    (room + gap) / among as f32 - gap
}

pub(crate) fn split(count: usize, columns: usize) -> Vec<usize> {
    let rows = count.div_ceil(columns.max(1));
    (0..rows)
        .map(|row| count / rows + usize::from(row >= rows - count % rows))
        .collect()
}

pub(crate) fn passes_tall(sheet: &Sheet, count: usize, wide: usize) -> usize {
    let columns = usual_columns(sheet, count, wide);
    let rows = count.div_ceil(columns);
    let each = match rows {
        1..=2 if sheet.width == Width::Wide => 3,
        1..=4 => 2,
        _ => 1,
    };
    rows * each
}

fn usual_columns(sheet: &Sheet, count: usize, wide: usize) -> usize {
    let usual = if count == 4 || count > 6 { 4 } else { 3 };
    fit(sheet.across(wide), 10.5, PASS_GAP)
        .min(usual)
        .min(count.max(1))
}

pub(crate) fn passes(sheet: &Sheet, count: usize, wide: usize, tall: usize, own: bool) -> Passes {
    let (across, down) = (sheet.across(wide), sheet.down(tall));
    let most = fit(across, 9., PASS_GAP).min(count.max(1));
    let high = |columns: usize| share(down, count.div_ceil(columns).max(1), PASS_GAP);
    let usual = usual_columns(sheet, count, wide);
    let columns = if own && high(usual) >= SLIP {
        usual
    } else {
        let far = |columns: usize| {
            let empty = columns * count.div_ceil(columns) - count;
            let ratio = share(across, columns, PASS_GAP) / high(columns);
            (ratio / 1.9).ln().abs() + empty as f32 * 0.12
        };
        (1..=most)
            .filter(|&columns| high(columns) >= SLIP)
            .min_by(|&a, &b| far(a).total_cmp(&far(b)))
            .unwrap_or(most)
    };
    let rows = count.div_ceil(columns).clamp(1, fit(down, SLIP, PASS_GAP));
    let face = match share(down, rows, PASS_GAP) {
        9.0.. => Face::Full,
        5.5.. => Face::Snug,
        _ => Face::Chip,
    };
    Passes {
        columns,
        rows,
        face,
    }
}

pub(crate) fn passes_held(sheet: &Sheet, wide: usize, tall: usize) -> usize {
    fit(sheet.across(wide), 10.5, PASS_GAP) * fit(sheet.down(tall), 5.75, PASS_GAP)
}

pub(crate) fn list_columns(sheet: &Sheet, wide: usize) -> usize {
    match sheet.across(wide) {
        66.0.. => 3,
        40.0.. => 2,
        _ => 1,
    }
}

fn tile_room(sheet: &Sheet, wide: usize) -> f32 {
    let edge = if sheet.width == Width::Wide { 2.5 } else { 2. };
    sheet.across(wide) - edge
}

pub(crate) fn tiles_tall(sheet: &Sheet, count: usize, wide: usize) -> usize {
    let room = tile_room(sheet, wide);
    let rows = count.div_ceil(fit(room, 11.5, TILE_GAP));
    if rows <= FEW_TILES {
        return 1 + 2 * rows;
    }
    let slips = count.div_ceil(fit(room, 9.5, SLIP_GAP)) as f32;
    let high = TILE_HEAD + slips * (SLIP + SLIP_GAP) - SLIP_GAP + sheet.gap;
    ((high / STEP).ceil() as usize).clamp(2, 7)
}

pub(crate) fn tiles_most(sheet: &Sheet, count: usize, wide: usize) -> usize {
    1 + 3 * count.div_ceil(fit(tile_room(sheet, wide), 11.5, TILE_GAP))
}

pub(crate) fn tiles(sheet: &Sheet, count: usize, wide: usize, tall: usize) -> Tiles {
    let room = tile_room(sheet, wide);
    let columns = fit(room, 11.5, TILE_GAP).min(count.max(1));
    let rows = count.div_ceil(columns).max(1);
    if share(sheet.down(tall) - TILE_HEAD, rows, TILE_GAP) < TILE_LEAST {
        let columns = fit(room, 9.5, SLIP_GAP).min(count.max(1));
        return Tiles {
            columns,
            rows: count.div_ceil(columns).max(1),
            slim: true,
            peeks: 0,
        };
    }
    let chip = if sheet.width == Width::Wide {
        2.25
    } else {
        1.875
    };
    Tiles {
        columns,
        rows,
        slim: false,
        peeks: fit(share(room, columns, TILE_GAP) - 1.75, chip, 0.3125),
    }
}
