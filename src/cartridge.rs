// From bugzmanov nes_ebook
const NES_TAG: [u8; 4] = [0x4E, 0x45, 0x53, 0x1A];
const PRG_ROM_PAGE_SIZE: usize = 16384;
const CHR_ROM_PAGE_SIZE: usize = 8192;

#[derive(Debug, PartialEq)]
pub enum Mirroring {
    VERTICAL,
    HORIZONTAL,
    FOURSCREEN,
}

pub struct Rom {
    pub prg_rom: Vec<u8>,
    pub chr_rom: Vec<u8>,
    pub mapper: u8,
    pub screen_mirroring: Mirroring,
    pub chr_is_ram: bool,
}

impl Rom {
    pub fn new(raw: &Vec<u8>) -> Result<Rom, String> {
        if raw.len() < 16 || &raw[0..4] != NES_TAG {
            return Err("File is not in iNES file format".to_string());
        }

        let mapper = (raw[7] & 0b1111_0000) | (raw[6] >> 4);

        // NES 2.0 headers are backward compatible with iNES as long as the extended fields
        // (mapper/submapper in byte 8, ROM size upper bits in byte 9) are not used
        let ines_ver = (raw[7] >> 2) & 0b11;
        match ines_ver {
            0 => {}
            2 if raw[8] == 0 && raw[9] == 0 => {}
            2 => return Err("NES2.0 extended mapper and ROM sizes are not supported".to_string()),
            _ => return Err("Unknown iNES header version".to_string()),
        }

        if mapper != 0 {
            return Err(format!("Mapper {} is not supported, only NROM (mapper 0)", mapper));
        }

        let four_screen = raw[6] & 0b1000 != 0;
        let vertical_mirroring = raw[6] & 0b1 != 0;
        let screen_mirroring = match (four_screen, vertical_mirroring) {
            (true, _) => Mirroring::FOURSCREEN,
            (false, true) => Mirroring::VERTICAL,
            (false, false) => Mirroring::HORIZONTAL,
        };

        let prg_rom_size = raw[4] as usize * PRG_ROM_PAGE_SIZE;
        let chr_rom_size = raw[5] as usize * CHR_ROM_PAGE_SIZE;

        let skip_trainer = raw[6] & 0b100 != 0;

        let prg_rom_start = 16 + if skip_trainer { 512 } else { 0 };
        let chr_rom_start = prg_rom_start + prg_rom_size;

        if prg_rom_size == 0 || raw.len() < chr_rom_start + chr_rom_size {
            return Err("File is truncated or has no program ROM".to_string());
        }

        // A cartridge without CHR ROM has 8KB of writable CHR RAM instead
        let chr_is_ram = chr_rom_size == 0;
        let chr_rom = if chr_is_ram {
            vec![0; CHR_ROM_PAGE_SIZE]
        } else {
            raw[chr_rom_start..(chr_rom_start + chr_rom_size)].to_vec()
        };

        Ok(Rom {
            prg_rom: raw[prg_rom_start..(prg_rom_start + prg_rom_size)].to_vec(),
            chr_rom: chr_rom,
            mapper: mapper,
            screen_mirroring: screen_mirroring,
            chr_is_ram: chr_is_ram,
        })
    }
}

#[cfg(test)]
pub mod test {
    use super::*;

    /// Build a minimal NROM image: `program` is placed at 0x8000 and the reset, NMI and IRQ/BRK
    /// vectors point at 0x8000, 0x9000 and 0xA000
    pub fn test_rom(program: &[u8]) -> Rom {
        let mut raw = vec![0x4E, 0x45, 0x53, 0x1A, 0x02, 0x01, 0x00, 0x00];
        raw.resize(16, 0);

        let mut prg = vec![0xEA; 2 * PRG_ROM_PAGE_SIZE];
        prg[..program.len()].copy_from_slice(program);
        prg[0x7FFA..0x8000].copy_from_slice(&[0x00, 0x90, 0x00, 0x80, 0x00, 0xA0]);

        raw.extend(prg);
        raw.extend(vec![0; CHR_ROM_PAGE_SIZE]);
        Rom::new(&raw).unwrap()
    }

    #[test]
    fn test_rejects_bad_files() {
        assert!(Rom::new(&vec![0x4E, 0x45, 0x53]).is_err());

        let mut truncated = vec![0x4E, 0x45, 0x53, 0x1A, 0x02, 0x01, 0x00, 0x00];
        truncated.resize(16 + 100, 0);
        assert!(Rom::new(&truncated).is_err());

        let mut mapper_1 = vec![0x4E, 0x45, 0x53, 0x1A, 0x01, 0x00, 0x10, 0x00];
        mapper_1.resize(16 + PRG_ROM_PAGE_SIZE, 0);
        assert!(Rom::new(&mapper_1).is_err());
    }

    #[test]
    fn test_nes2_header() {
        // Plain NROM cartridge with a NES 2.0 header is accepted
        let mut raw = vec![0x4E, 0x45, 0x53, 0x1A, 0x01, 0x01, 0x00, 0x08];
        raw.resize(16 + PRG_ROM_PAGE_SIZE + CHR_ROM_PAGE_SIZE, 0);
        assert!(Rom::new(&raw).is_ok());

        // ...but not one that uses the extended ROM size bits
        raw[9] = 0x01;
        assert!(Rom::new(&raw).is_err());
    }

    #[test]
    fn test_chr_ram_cartridge() {
        let mut raw = vec![0x4E, 0x45, 0x53, 0x1A, 0x01, 0x00, 0x00, 0x00];
        raw.resize(16 + PRG_ROM_PAGE_SIZE, 0);

        let rom = Rom::new(&raw).unwrap();
        assert!(rom.chr_is_ram);
        assert_eq!(rom.chr_rom.len(), CHR_ROM_PAGE_SIZE);
    }
}
