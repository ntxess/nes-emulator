// Turns the PPU's memory into a picture, one whole frame at a time.
//
// This is a frame renderer rather than a cycle accurate one: it draws the screen from the state the PPU is
// in at the end of the frame. That is enough for games that do not change scrolling or graphics settings
// in the middle of a frame (split screen status bars need a scanline renderer).
// Reference: https://www.nesdev.org/wiki/PPU_rendering
use crate::ppu::PPU;

pub const WIDTH: usize = 256;
pub const HEIGHT: usize = 240;

// The 64 colors the NES can produce, as RGB
#[rustfmt::skip]
pub static SYSTEM_PALETTE: [(u8, u8, u8); 64] = [
    (0x80, 0x80, 0x80), (0x00, 0x3D, 0xA6), (0x00, 0x12, 0xB0), (0x44, 0x00, 0x96), (0xA1, 0x00, 0x5E), (0xC7, 0x00, 0x28), (0xBA, 0x06, 0x00), (0x8C, 0x17, 0x00),
    (0x5C, 0x2F, 0x00), (0x10, 0x45, 0x00), (0x05, 0x4A, 0x00), (0x00, 0x47, 0x2E), (0x00, 0x41, 0x66), (0x00, 0x00, 0x00), (0x05, 0x05, 0x05), (0x05, 0x05, 0x05),
    (0xC7, 0xC7, 0xC7), (0x00, 0x77, 0xFF), (0x21, 0x55, 0xFF), (0x82, 0x37, 0xFA), (0xEB, 0x2F, 0xB5), (0xFF, 0x29, 0x50), (0xFF, 0x22, 0x00), (0xD6, 0x32, 0x00),
    (0xC4, 0x62, 0x00), (0x35, 0x80, 0x00), (0x05, 0x8F, 0x00), (0x00, 0x8A, 0x55), (0x00, 0x99, 0xCC), (0x21, 0x21, 0x21), (0x09, 0x09, 0x09), (0x09, 0x09, 0x09),
    (0xFF, 0xFF, 0xFF), (0x0F, 0xD7, 0xFF), (0x69, 0xA2, 0xFF), (0xD4, 0x80, 0xFF), (0xFF, 0x45, 0xF3), (0xFF, 0x61, 0x8B), (0xFF, 0x88, 0x33), (0xFF, 0x9C, 0x12),
    (0xFA, 0xBC, 0x20), (0x9F, 0xE3, 0x0E), (0x2B, 0xF0, 0x35), (0x0C, 0xF0, 0xA4), (0x05, 0xFB, 0xFF), (0x5E, 0x5E, 0x5E), (0x0D, 0x0D, 0x0D), (0x0D, 0x0D, 0x0D),
    (0xFF, 0xFF, 0xFF), (0xA6, 0xFC, 0xFF), (0xB3, 0xEC, 0xFF), (0xDA, 0xAB, 0xEB), (0xFF, 0xA8, 0xF9), (0xFF, 0xAB, 0xB3), (0xFF, 0xD2, 0xB0), (0xFF, 0xEF, 0xA6),
    (0xFF, 0xF7, 0x9C), (0xD7, 0xE8, 0x95), (0xA6, 0xED, 0xAF), (0xA2, 0xF2, 0xDA), (0x99, 0xFF, 0xFC), (0xDD, 0xDD, 0xDD), (0x11, 0x11, 0x11), (0x11, 0x11, 0x11),
];

/// A 256x240 picture, 3 bytes (red, green, blue) per pixel
pub struct Frame {
    pub data: Vec<u8>,
}

impl Frame {
    pub fn new() -> Self {
        Frame {
            data: vec![0; WIDTH * HEIGHT * 3],
        }
    }

    pub fn set_pixel(&mut self, x: usize, y: usize, rgb: (u8, u8, u8)) {
        if x < WIDTH && y < HEIGHT {
            let base = (y * WIDTH + x) * 3;
            self.data[base] = rgb.0;
            self.data[base + 1] = rgb.1;
            self.data[base + 2] = rgb.2;
        }
    }

    pub fn pixel(&self, x: usize, y: usize) -> (u8, u8, u8) {
        let base = (y * WIDTH + x) * 3;
        (self.data[base], self.data[base + 1], self.data[base + 2])
    }

    /// The frame as a binary PPM image file
    pub fn to_ppm(&self) -> Vec<u8> {
        let mut file = format!("P6\n{} {}\n255\n", WIDTH, HEIGHT).into_bytes();
        file.extend(&self.data);
        file
    }
}

fn system_color(palette_entry: u8) -> (u8, u8, u8) {
    SYSTEM_PALETTE[(palette_entry & 0x3f) as usize]
}

// A pattern table tile is 16 bytes: 8 rows of the low bit plane followed by 8 rows of the high bit plane.
// Returns the 2 bit color number (0 = transparent) of one pixel of a tile
fn tile_pixel(ppu: &PPU, pattern_table: u16, tile: u8, x: usize, y: usize) -> u8 {
    let addr = pattern_table as usize + tile as usize * 16 + y;
    let lo = ppu.chr_rom.get(addr).copied().unwrap_or(0);
    let hi = ppu.chr_rom.get(addr + 8).copied().unwrap_or(0);
    let bit = 7 - x;
    ((hi >> bit) & 1) << 1 | ((lo >> bit) & 1)
}

// Color number (0 = transparent) and palette number of the background at a screen position
fn background_pixel(ppu: &PPU, x: usize, y: usize) -> (u8, u8) {
    // The four nametables form a 512x480 plane that wraps around in both directions. The base nametable
    // selected in the control register and the scroll registers give the top left corner of the screen
    let base_nametable = (ppu.reg_ctrl.bits() & 0b11) as usize;
    let world_x = x + ppu.reg_scroll_x as usize + (base_nametable & 1) * WIDTH;
    let world_y = y + ppu.reg_scroll_y as usize + (base_nametable >> 1) * HEIGHT;

    let nametable = ((world_y / HEIGHT) % 2) * 2 + (world_x / WIDTH) % 2;
    let nametable_addr = 0x2000 + (nametable * 0x400) as u16;
    let (pixel_x, pixel_y) = (world_x % WIDTH, world_y % HEIGHT);
    let (column, row) = (pixel_x / 8, pixel_y / 8);

    let tile = ppu.vram[ppu.mirror_vram_addr(nametable_addr + (row * 32 + column) as u16) as usize];
    let color = tile_pixel(ppu, ppu.ctrl_bg_addr(), tile, pixel_x % 8, pixel_y % 8);

    // The attribute table holds one byte per 4x4 tile block, 2 bits for each 2x2 tile quadrant
    let attr_addr = nametable_addr + 0x3c0 + (row / 4 * 8 + column / 4) as u16;
    let attr = ppu.vram[ppu.mirror_vram_addr(attr_addr) as usize];
    let shift = ((row % 4 / 2) * 2 + (column % 4 / 2)) * 2;
    let palette = (attr >> shift) & 0b11;

    (color, palette)
}

fn render_background(ppu: &PPU, frame: &mut Frame, opaque: &mut [bool]) {
    let backdrop = system_color(ppu.palette_tbl[0]);
    let visible = ppu.mask_show_bg();

    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (color, palette) = if visible && (x >= 8 || ppu.mask_leftmost_bg()) {
                background_pixel(ppu, x, y)
            } else {
                (0, 0)
            };

            opaque[y * WIDTH + x] = color != 0;
            let rgb = if color == 0 {
                backdrop
            } else {
                system_color(ppu.palette_tbl[(palette * 4 + color) as usize])
            };
            frame.set_pixel(x, y, rgb);
        }
    }
}

fn render_sprites(ppu: &PPU, frame: &mut Frame, opaque: &[bool]) {
    if !ppu.mask_show_sprt() {
        return;
    }
    let height = ppu.ctrl_sprt_size() as usize;

    // Sprites earlier in OAM are drawn on top, so draw them last
    for sprite in ppu.reg_oam_data.chunks(4).rev() {
        // Sprite data is delayed by one scanline, so a sprite appears one pixel below its Y value
        let sprite_y = sprite[0] as usize + 1;
        let tile = sprite[1];
        let attr = sprite[2];
        let sprite_x = sprite[3] as usize;

        let palette = attr & 0b11;
        let behind_background = attr & 0b0010_0000 != 0;
        let flip_horizontal = attr & 0b0100_0000 != 0;
        let flip_vertical = attr & 0b1000_0000 != 0;

        for row in 0..height {
            let y = sprite_y + row;
            if y >= HEIGHT {
                break;
            }
            let tile_row = if flip_vertical { height - 1 - row } else { row };

            // 8x16 sprites take the pattern table from bit 0 of the tile number and use two stacked tiles
            let (pattern_table, tile_number) = if height == 16 {
                ((tile as u16 & 1) * 0x1000, (tile & 0xfe) + (tile_row / 8) as u8)
            } else {
                (ppu.ctrl_sprt_addr(), tile)
            };

            for column in 0..8 {
                let x = sprite_x + column;
                if x >= WIDTH || (x < 8 && !ppu.mask_leftmost_sprt()) {
                    continue;
                }
                let tile_column = if flip_horizontal { 7 - column } else { column };

                let color = tile_pixel(ppu, pattern_table, tile_number, tile_column, tile_row % 8);
                if color == 0 || (behind_background && opaque[y * WIDTH + x]) {
                    continue;
                }
                frame.set_pixel(x, y, system_color(ppu.palette_tbl[(0x10 + palette * 4 + color) as usize]));
            }
        }
    }
}

pub fn render(ppu: &PPU, frame: &mut Frame) {
    let mut opaque = vec![false; WIDTH * HEIGHT];
    render_background(ppu, frame, &mut opaque);
    render_sprites(ppu, frame, &opaque);
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::cartridge::Mirroring;

    // CHR with tile 1 solid color 1, tile 2 solid color 3, and tile 3 with only its top left pixel set
    fn test_ppu() -> PPU {
        let mut chr = vec![0; 0x2000];
        for row in 0..8 {
            chr[16 + row] = 0xff;
            chr[32 + row] = 0xff;
            chr[32 + 8 + row] = 0xff;
        }
        chr[48] = 0x80;

        let mut ppu = PPU::new(chr, Mirroring::VERTICAL);
        ppu.write_mask(0b0001_1110);
        ppu.palette_tbl[0] = 0x0f; // backdrop: black
        ppu.palette_tbl[1] = 0x30; // background palette 0: white
        ppu.palette_tbl[4 + 3] = 0x16; // background palette 1, color 3: red
        ppu.palette_tbl[0x11] = 0x2a; // sprite palette 0: green
        // Hide all sprites below the screen
        for sprite in ppu.reg_oam_data.chunks_mut(4) {
            sprite[0] = 0xf0;
        }
        ppu
    }

    fn rendered(ppu: &PPU) -> Frame {
        let mut frame = Frame::new();
        render(ppu, &mut frame);
        frame
    }

    #[test]
    fn test_background_tiles_and_attributes() {
        let mut ppu = test_ppu();
        ppu.vram[0] = 1; // tile (0, 0)
        ppu.vram[2 * 32 + 3] = 2; // tile (3, 2): bottom right quadrant of attribute byte 0
        ppu.vram[1 * 32 + 3] = 2; // tile (3, 1): top right quadrant, which stays on palette 0
        ppu.vram[0x3c0] = 0b0100_0000; // palette 1 for the bottom right quadrant
        ppu.palette_tbl[3] = 0x21; // background palette 0, color 3: blue

        let frame = rendered(&ppu);
        assert_eq!(frame.pixel(0, 0), system_color(0x30));
        assert_eq!(frame.pixel(7, 7), system_color(0x30));
        assert_eq!(frame.pixel(8, 0), system_color(0x0f));
        assert_eq!(frame.pixel(3 * 8, 2 * 8), system_color(0x16));
        assert_eq!(frame.pixel(3 * 8, 1 * 8), system_color(0x21));
    }

    #[test]
    fn test_background_scrolling_wraps_into_next_nametable() {
        let mut ppu = test_ppu();
        // Vertical mirroring: second nametable is at vram 0x400. Put a tile in its top left corner
        ppu.vram[0x400] = 1;
        ppu.write_scroll(248);
        ppu.write_scroll(0);

        let frame = rendered(&ppu);
        assert_eq!(frame.pixel(8, 0), system_color(0x30));
        assert_eq!(frame.pixel(16, 0), system_color(0x0f));

        // Selecting nametable 1 as the base shows the same tile without scrolling
        ppu.read_status();
        ppu.write_scroll(0);
        ppu.write_scroll(0);
        ppu.write_ctrl(0b01);
        assert_eq!(rendered(&ppu).pixel(0, 0), system_color(0x30));
    }

    #[test]
    fn test_background_hidden_by_mask() {
        let mut ppu = test_ppu();
        ppu.vram[0] = 1;
        ppu.vram[1] = 1;

        ppu.write_mask(0b0001_1100); // hide the leftmost 8 background pixels
        let frame = rendered(&ppu);
        assert_eq!(frame.pixel(0, 0), system_color(0x0f));
        assert_eq!(frame.pixel(8, 0), system_color(0x30));

        ppu.write_mask(0b0001_0110); // background off
        assert_eq!(rendered(&ppu).pixel(8, 0), system_color(0x0f));
    }

    #[test]
    fn test_sprite_position_and_flipping() {
        let mut ppu = test_ppu();
        // Sprite 0: tile 3 (single pixel in its top left corner) at x 100, y 50
        ppu.reg_oam_data[0..4].copy_from_slice(&[50, 3, 0, 100]);

        let frame = rendered(&ppu);
        assert_eq!(frame.pixel(100, 51), system_color(0x2a)); // one line below its Y value
        assert_eq!(frame.pixel(101, 51), system_color(0x0f));

        ppu.reg_oam_data[2] = 0b0100_0000; // horizontal flip
        assert_eq!(rendered(&ppu).pixel(107, 51), system_color(0x2a));

        ppu.reg_oam_data[2] = 0b1000_0000; // vertical flip
        assert_eq!(rendered(&ppu).pixel(100, 58), system_color(0x2a));
    }

    #[test]
    fn test_sprite_priority() {
        let mut ppu = test_ppu();
        ppu.vram[0] = 1; // opaque background tile at (0, 0)
        ppu.write_mask(0b0001_1110);

        // Sprite in front of the background
        ppu.reg_oam_data[0..4].copy_from_slice(&[0xff, 1, 0, 0]);
        ppu.reg_oam_data[0] = 0; // y = 0 -> drawn from line 1
        assert_eq!(rendered(&ppu).pixel(0, 1), system_color(0x2a));

        // Behind the background it only shows where the background is transparent
        ppu.reg_oam_data[2] = 0b0010_0000;
        ppu.reg_oam_data[3] = 4;
        let frame = rendered(&ppu);
        assert_eq!(frame.pixel(4, 1), system_color(0x30));
        assert_eq!(frame.pixel(8, 1), system_color(0x2a));

        // Lower OAM index wins when two sprites overlap
        ppu.palette_tbl[0x15] = 0x16;
        ppu.reg_oam_data[0..4].copy_from_slice(&[100, 1, 0, 100]);
        ppu.reg_oam_data[4..8].copy_from_slice(&[100, 1, 1, 100]);
        assert_eq!(rendered(&ppu).pixel(100, 101), system_color(0x2a));
    }

    #[test]
    fn test_sprites_hidden_by_mask() {
        let mut ppu = test_ppu();
        ppu.reg_oam_data[0..4].copy_from_slice(&[50, 1, 0, 100]);
        ppu.write_mask(0b0000_1110);
        assert_eq!(rendered(&ppu).pixel(100, 51), system_color(0x0f));
    }
}
