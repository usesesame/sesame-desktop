use crate::widgets::brand_mark;
use latticeui::css::sheet::Stylesheet;
use latticeui::platform::{App, shell::TrayPicture};
use latticeui::raster::Canvas;
use latticeui::style::value::Rgba;
use latticeui::text::SystemText;
use latticeui::ui::{Context, El, Program, Runtime, el};

const SIDES: [u32; 5] = [16, 22, 32, 48, 64];
const SHEET: &str = "body { margin: 0; background: transparent } \
    .tray-mark { display: block; width: 100vw; height: 100vh }";

struct Mark;

impl Program for Mark {
    type Msg = ();

    fn view(&self) -> El<()> {
        el("body").child(brand_mark("tray-mark"))
    }

    fn update(&mut self, (): (), _: &mut Context<()>) {}
}

fn picture(side: u32) -> TrayPicture {
    let length = side as f32;
    let style = crate::stylist(Stylesheet::parse(SHEET), length, length, false);
    let mut page = Runtime::new(Mark, style, SystemText::new());
    let side = side as usize;
    let mut canvas = Canvas::new(side, side, 1., Rgba::TRANSPARENT);
    page.draw(&mut canvas);
    let pixels: Vec<u8> = (0..side * side)
        .flat_map(|at| canvas.pixel(at % side, at / side))
        .collect();
    TrayPicture::from_rgba(side as u32, &pixels)
}

pub(super) fn pictures() -> Vec<TrayPicture> {
    SIDES.map(picture).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tray_shows_the_yellow_mark_with_clear_corners() {
        for picture in pictures() {
            let side = picture.side as usize;
            let at = |x: usize, y: usize| -> [u8; 4] {
                picture.argb[(y * side + x) * 4..][..4].try_into().unwrap()
            };
            assert_eq!(at(0, 0)[0], 0, "{side}");
            assert_eq!(at(side - 1, side - 1)[0], 0, "{side}");
            assert_eq!(at(side / 2, side / 12), [255, 0xf1, 0xc7, 0x58], "{side}");
            let hole = at(side / 2, side * 2 / 5);
            assert_eq!(hole, [255, 0x29, 0x40, 0x33], "{side}");
        }
    }
}
