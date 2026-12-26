// Standard NES controller, read serially through 0x4016.
// Reference: https://www.nesdev.org/wiki/Standard_controller
bitflags! {
    // Bit order is the order the buttons are shifted out to the CPU
    pub struct JoypadButton: u8 {
        const BUTTON_A = 0b00000001;
        const BUTTON_B = 0b00000010;
        const SELECT   = 0b00000100;
        const START    = 0b00001000;
        const UP       = 0b00010000;
        const DOWN     = 0b00100000;
        const LEFT     = 0b01000000;
        const RIGHT    = 0b10000000;
    }
}

pub struct Joypad {
    strobe:       bool,
    button_index: u8,
    status:       JoypadButton,
}

impl Joypad {
    pub fn new() -> Self {
        Joypad {
            strobe:       false,
            button_index: 0,
            status:       JoypadButton::from_bits_truncate(0),
        }
    }

    // While the strobe bit is high the controller keeps reloading its shift register, so every read
    // returns button A. When it goes low the buttons can be read out one at a time
    pub fn write(&mut self, data: u8) {
        self.strobe = data & 1 == 1;
        if self.strobe {
            self.button_index = 0;
        }
    }

    pub fn read(&mut self) -> u8 {
        // After all 8 buttons have been read an official controller returns 1
        if self.button_index > 7 {
            return 1;
        }

        let response = (self.status.bits() >> self.button_index) & 1;
        if !self.strobe {
            self.button_index += 1;
        }
        response
    }

    pub fn set_button(&mut self, button: JoypadButton, pressed: bool) {
        self.status.set(button, pressed);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_buttons_are_read_in_order() {
        let mut joypad = Joypad::new();
        joypad.set_button(JoypadButton::BUTTON_A, true);
        joypad.set_button(JoypadButton::START, true);
        joypad.set_button(JoypadButton::RIGHT, true);

        joypad.write(1);
        joypad.write(0);

        let bits: Vec<u8> = (0..8).map(|_| joypad.read()).collect();
        assert_eq!(bits, vec![1, 0, 0, 1, 0, 0, 0, 1]);

        // Further reads return 1 until the controller is strobed again
        assert_eq!(joypad.read(), 1);

        joypad.set_button(JoypadButton::BUTTON_A, false);
        joypad.write(1);
        joypad.write(0);
        assert_eq!(joypad.read(), 0);
    }

    #[test]
    fn test_strobe_high_keeps_returning_button_a() {
        let mut joypad = Joypad::new();
        joypad.set_button(JoypadButton::BUTTON_A, true);

        joypad.write(1);
        assert_eq!(joypad.read(), 1);
        assert_eq!(joypad.read(), 1);
        assert_eq!(joypad.read(), 1);
    }
}
