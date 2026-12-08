use crate::{
    Error, Offset, Result,
    data::{Address, Nibble, OpCode, RegisterIndex, Word},
    image::Image,
    platform::{Platform, Point, Sprite},
};

const STACK_CAPACITY: usize = 16;
#[derive(Default, Clone)]
pub struct CallStack {
    data: [Address; STACK_CAPACITY],
    len: usize,
}

impl CallStack {
    pub fn push(&mut self, address: Address) -> Result<()> {
        match self.len {
            STACK_CAPACITY => Err(Error::StackOverflow),
            _ => {
                self.data[self.len] = address;
                self.len += 1;
                Ok(())
            }
        }
    }

    pub fn pop(&mut self) -> Result<Address> {
        match self.len {
            0 => Err(Error::StackUnderflow),
            _ => {
                self.len -= 1;
                let ret = self.data[self.len];
                self.data[self.len] = Address::new(0);
                Ok(ret)
            }
        }
    }

    pub fn inner(&self) -> &[Address] {
        &self.data
    }
}

////////////////////////////////////////////////////////////////////////////////

pub const SCREEN_WIDTH: usize = 64;
pub const SCREEN_HEIGHT: usize = 32;

pub const FONT_ADDRESS: Address = Address::new(0x0);
pub const FONT_HEIGHT: Offset = 5;
pub const FONT_SPRITES: [u8; 16 * FONT_HEIGHT as usize] = [
    0xF0, 0x90, 0x90, 0x90, 0xF0, // 0
    0x20, 0x60, 0x20, 0x20, 0x70, // 1
    0xF0, 0x10, 0xF0, 0x80, 0xF0, // 2
    0xF0, 0x10, 0xF0, 0x10, 0xF0, // 3
    0x90, 0x90, 0xF0, 0x10, 0x10, // 4
    0xF0, 0x80, 0xF0, 0x10, 0xF0, // 5
    0xF0, 0x80, 0xF0, 0x90, 0xF0, // 6
    0xF0, 0x10, 0x20, 0x40, 0x40, // 7
    0xF0, 0x90, 0xF0, 0x90, 0xF0, // 8
    0xF0, 0x90, 0xF0, 0x10, 0xF0, // 9
    0xF0, 0x90, 0xF0, 0x90, 0x90, // A
    0xE0, 0x90, 0xE0, 0x90, 0xE0, // B
    0xF0, 0x80, 0x80, 0x80, 0xF0, // C
    0xE0, 0x90, 0x90, 0x90, 0xE0, // D
    0xF0, 0x80, 0xF0, 0x80, 0xF0, // E
    0xF0, 0x80, 0xF0, 0x80, 0x80, // F
];

const REGISTERS_AMOUNT: usize = 16;

////////////////////////////////////////////////////////////////////////////////

#[derive(Clone)]
pub struct Interpreter<P: Platform> {
    platform: P,
    registers: [Word; REGISTERS_AMOUNT],
    index_register: Address,
    call_stack: CallStack,
    memory: [Word; Address::DOMAIN_SIZE],
    program_counter: Address,
}

impl<P: Platform> Interpreter<P> {
    pub fn new(image: impl Image, platform: P) -> Self {
        let mut memory: [Word; Address::DOMAIN_SIZE] = [0; Address::DOMAIN_SIZE];
        image.load_into_memory(&mut memory);
        Self {
            platform,
            registers: [0; REGISTERS_AMOUNT],
            index_register: Address::new(0),
            call_stack: CallStack::default(),
            memory,
            program_counter: image.entry_point(),
        }
    }

    pub fn platform(&self) -> &P {
        &self.platform
    }

    pub fn platform_mut(&mut self) -> &mut P {
        &mut self.platform
    }

    pub fn run_next_instruction(&mut self) -> Result<()> {
        let opcode: OpCode = self.get_opcode();
        let instruction: Operation = match Operation::try_from(opcode) {
            Err(_) => return Err(Error::UnknownOpCode(opcode)),
            Ok(instr) => instr,
        };
        self.advance();
        match instruction {
            Operation::ClearScreen => {
                self.platform.clear_screen();
                Ok(())
            }
            Operation::Return => self.call_stack.pop().map(|addr| {
                self.program_counter = addr;
            }),
            Operation::Jump(address) => {
                self.program_counter = address;
                Ok(())
            }
            Operation::Call(addr) => self.call_stack.push(self.program_counter).map(|()| {
                self.program_counter = addr;
            }),
            Operation::SkipIfEqual(x, y) => {
                self.advance_if(self.registers[x.as_usize()] == y);
                Ok(())
            }
            Operation::SkipIfNotEqual(x, y) => {
                self.advance_if(self.registers[x.as_usize()] != y);
                Ok(())
            }
            Operation::SkipIfRegistersEqual(x, y) => {
                self.advance_if(self.registers[x.as_usize()] == self.registers[y.as_usize()]);
                Ok(())
            }
            Operation::SetRegister(register_index, value) => {
                self.registers[register_index.as_usize()] = value;
                Ok(())
            }
            Operation::AddValue(reg_index, value) => {
                self.registers[reg_index.as_usize()] =
                    self.registers[reg_index.as_usize()].wrapping_add(value);
                Ok(())
            }
            Operation::SetToRegister(x, y) => {
                self.registers[x.as_usize()] = self.registers[y.as_usize()];
                Ok(())
            }
            Operation::Or(x, y) => {
                self.registers[x.as_usize()] |= self.registers[y.as_usize()];
                self.registers[0xF] = 0;
                Ok(())
            }
            Operation::And(x, y) => {
                self.registers[x.as_usize()] &= self.registers[y.as_usize()];
                self.registers[0xF] = 0;
                Ok(())
            }
            Operation::Xor(x, y) => {
                self.registers[x.as_usize()] ^= self.registers[y.as_usize()];
                self.registers[0xF] = 0;
                Ok(())
            }
            Operation::AddRegister(x, y) => {
                self.perform_reg_with_overflow(x, y, |a, b| a.overflowing_add(b));
                Ok(())
            }
            Operation::SubRegister(x, y) => {
                self.perform_reg_with_overflow(x, y, |a, b| {
                    let (result, overflow) = a.overflowing_sub(b);
                    (result, !overflow)
                });
                Ok(())
            }
            Operation::ShiftRight(x, y) => {
                self.perform_reg_with_overflow(x, y, |_, b| (b.wrapping_shr(1), b & 1 != 0));
                Ok(())
            }
            Operation::SubRegisterReversed(x, y) => {
                self.perform_reg_with_overflow(x, y, |a, b| {
                    let (result, overflow) = b.overflowing_sub(a);
                    (result, !overflow)
                });
                Ok(())
            }
            Operation::ShiftLeft(x, y) => {
                self.perform_reg_with_overflow(x, y, |_, b| {
                    (b.wrapping_shl(1), (b & (1 << 7)) != 0)
                });
                Ok(())
            }
            Operation::SkipIfRegistersNotEqual(x, y) => {
                self.advance_if(self.registers[x.as_usize()] != self.registers[y.as_usize()]);
                Ok(())
            }
            Operation::SetIndexRegister(value) => {
                self.index_register = value;
                Ok(())
            }
            Operation::JumpV0(n) => {
                self.program_counter =
                    Address::new(n.as_usize() as u16 + self.registers[0x0] as u16);
                Ok(())
            }
            Operation::SetToRandom(_, _) => Err(Error::UnsupportedOperation(instruction)),
            Operation::Draw(x, y, n) => {
                let index_value = self.index_register.as_usize();
                let overlap = self.platform.draw_sprite(
                    Point {
                        x: self.registers[x.as_usize()],
                        y: self.registers[y.as_usize()],
                    },
                    Sprite::new(&self.memory[index_value..index_value + n.as_usize()]),
                );
                let register_value = match overlap {
                    true => 1u8,
                    false => 0u8,
                };
                self.registers[0xF] = register_value;
                Ok(())
            }
            Operation::SkipIfKeyDown(x) => {
                self.advance_if(self.key_pressed(x));
                Ok(())
            }
            Operation::SkipIfKeyUp(x) => {
                self.advance_if(!self.key_pressed(x));
                Ok(())
            }
            Operation::GetDelayTimer(x) => {
                self.registers[x.as_usize()] = self.platform.get_delay_timer();
                Ok(())
            }
            Operation::WaitForKey(x) => {
                match self.platform.consume_key_press() {
                    None => {
                        self.program_counter += -2;
                    }
                    Some(key) => {
                        self.registers[x.as_usize()] = key.as_u8();
                    }
                };
                Ok(())
            }
            Operation::SetDelayTimer(x) => {
                self.platform.set_delay_timer(self.registers[x.as_usize()]);
                Ok(())
            }
            Operation::SetSoundTimer(x) => {
                self.platform.set_sound_timer(self.registers[x.as_usize()]);
                Ok(())
            }
            Operation::IncrementIndexRegister(x) => {
                let result = self
                    .index_register
                    .as_usize()
                    .wrapping_add(self.registers[x.as_usize()] as usize)
                    % Address::DOMAIN_SIZE;
                self.index_register = Address::new(result as u16);
                Ok(())
            }
            Operation::SetIndexRegisterToSprite(_) => Err(Error::UnsupportedOperation(instruction)),
            Operation::ToDecimal(x) => {
                let value = self.registers[x.as_usize()];
                let index_value = self.index_register.as_usize();
                self.memory[index_value] = (value / 100) % 10;
                self.memory[index_value + 1] = (value / 10) % 10;
                self.memory[index_value + 2] = value % 10;
                Ok(())
            }
            Operation::WriteMemory(x) => {
                let i_val = self.index_register.as_usize();
                let len = x.as_usize() + 1;
                self.memory[i_val..i_val + len].copy_from_slice(&self.registers[..len]);
                self.index_register += x.as_offset() + 1;
                Ok(())
            }
            Operation::ReadMemory(x) => {
                let i_val = self.index_register.as_usize();
                let len = x.as_usize() + 1;
                self.registers[..len].copy_from_slice(&self.memory[i_val..i_val + len]);
                self.index_register += x.as_offset() + 1;
                Ok(())
            }
        }
    }

    fn get_opcode(&self) -> OpCode {
        let ind = self.program_counter.as_usize();
        OpCode::from_bytes(self.memory[ind], self.memory[ind + 1])
    }

    fn advance(&mut self) {
        self.program_counter += 2
    }

    fn advance_if(&mut self, predicate: bool) {
        if predicate {
            self.advance()
        }
    }

    fn perform_with_overflow(
        &mut self,
        index: RegisterIndex,
        word: Word,
        f: impl Fn(Word, Word) -> (Word, bool),
    ) {
        let (result, overflow) = f(self.registers[index.as_usize()], word);
        self.registers[index.as_usize()] = result;
        self.registers[0xF] = overflow as Word
    }
    fn perform_reg_with_overflow(
        &mut self,
        i1: RegisterIndex,
        i2: RegisterIndex,
        f: impl Fn(Word, Word) -> (Word, bool),
    ) {
        self.perform_with_overflow(i1, self.registers[i2.as_usize()], f)
    }

    fn key_pressed(&self, x: RegisterIndex) -> bool {
        self.platform
            .is_key_down(OpCode::from_bytes(self.registers[x.as_usize()], 0).extract_nibble(1))
    }
}

////////////////////////////////////////////////////////////////////////////////

#[derive(Debug, Clone, Copy)]
pub enum Operation {
    ClearScreen,
    Return,
    Jump(Address),
    Call(Address),
    SkipIfEqual(RegisterIndex, Word),
    SkipIfNotEqual(RegisterIndex, Word),
    SkipIfRegistersEqual(RegisterIndex, RegisterIndex),
    SetRegister(RegisterIndex, Word),
    AddValue(RegisterIndex, Word),
    SetToRegister(RegisterIndex, RegisterIndex),
    Or(RegisterIndex, RegisterIndex),
    And(RegisterIndex, RegisterIndex),
    Xor(RegisterIndex, RegisterIndex),
    AddRegister(RegisterIndex, RegisterIndex),
    SubRegister(RegisterIndex, RegisterIndex),
    ShiftRight(RegisterIndex, RegisterIndex),
    SubRegisterReversed(RegisterIndex, RegisterIndex),
    ShiftLeft(RegisterIndex, RegisterIndex),
    SkipIfRegistersNotEqual(RegisterIndex, RegisterIndex),
    SetIndexRegister(Address),
    JumpV0(Address),
    SetToRandom(RegisterIndex, Word),
    Draw(RegisterIndex, RegisterIndex, Nibble),
    SkipIfKeyDown(RegisterIndex),
    SkipIfKeyUp(RegisterIndex),
    GetDelayTimer(RegisterIndex),
    WaitForKey(RegisterIndex),
    SetDelayTimer(RegisterIndex),
    SetSoundTimer(RegisterIndex),
    IncrementIndexRegister(RegisterIndex),
    SetIndexRegisterToSprite(Nibble),
    ToDecimal(RegisterIndex),
    WriteMemory(Nibble),
    ReadMemory(Nibble),
}

impl TryFrom<OpCode> for Operation {
    type Error = ();

    fn try_from(code: OpCode) -> core::result::Result<Self, ()> {
        let nibbles: [Nibble; 4] = [
            code.extract_nibble(0),
            code.extract_nibble(1),
            code.extract_nibble(2),
            code.extract_nibble(3),
        ];
        let words: [Word; 2] = [code.extract_word(0), code.extract_word(1)];
        let address: Address = code.extract_address();
        let op = match code {
            // Test 1
            _ if code.matches(b"00E0") => Self::ClearScreen,
            _ if code.matches(b"6xnn") => Self::SetRegister(nibbles[1], words[1]),
            _ if code.matches(b"Annn") => Self::SetIndexRegister(address),
            _ if code.matches(b"1nnn") => Self::Jump(address),
            _ if code.matches(b"Dxyn") => Self::Draw(nibbles[1], nibbles[2], nibbles[3]),
            // Test 2
            _ if code.matches(b"7xnn") => Self::AddValue(nibbles[1], words[1]),
            // Test 3
            _ if code.matches(b"3xnn") => Self::SkipIfEqual(nibbles[1], words[1]),
            _ if code.matches(b"4xnn") => Self::SkipIfNotEqual(nibbles[1], words[1]),
            _ if code.matches(b"5xy0") => Self::SkipIfRegistersEqual(nibbles[1], nibbles[2]),
            _ if code.matches(b"9xy0") => Self::SkipIfRegistersNotEqual(nibbles[1], nibbles[2]),
            _ if code.matches(b"2nnn") => Self::Call(address),
            _ if code.matches(b"00EE") => Self::Return,
            _ if code.matches(b"8xy0") => Self::SetToRegister(nibbles[1], nibbles[2]),
            _ if code.matches(b"8xy1") => Self::Or(nibbles[1], nibbles[2]),
            _ if code.matches(b"8xy2") => Self::And(nibbles[1], nibbles[2]),
            _ if code.matches(b"8xy3") => Self::Xor(nibbles[1], nibbles[2]),
            _ if code.matches(b"8xy4") => Self::AddRegister(nibbles[1], nibbles[2]),
            _ if code.matches(b"8xy5") => Self::SubRegister(nibbles[1], nibbles[2]),
            _ if code.matches(b"8xy7") => Self::SubRegisterReversed(nibbles[1], nibbles[2]),
            _ if code.matches(b"8xy6") => Self::ShiftRight(nibbles[1], nibbles[2]),
            _ if code.matches(b"8xyE") => Self::ShiftLeft(nibbles[1], nibbles[2]),
            _ if code.matches(b"Fx65") => Self::ReadMemory(nibbles[1]),
            _ if code.matches(b"Fx55") => Self::WriteMemory(nibbles[1]),
            _ if code.matches(b"Fx33") => Self::ToDecimal(nibbles[1]),
            _ if code.matches(b"Fx1E") => Self::IncrementIndexRegister(nibbles[1]),
            // Test 5
            _ if code.matches(b"Ex9E") => Self::SkipIfKeyDown(nibbles[1]),
            _ if code.matches(b"ExA1") => Self::SkipIfKeyUp(nibbles[1]),
            _ if code.matches(b"Fx15") => Self::SetDelayTimer(nibbles[1]),
            _ if code.matches(b"Fx18") => Self::SetSoundTimer(nibbles[1]),
            _ if code.matches(b"Fx07") => Self::GetDelayTimer(nibbles[1]),
            _ if code.matches(b"Bnnn") => Self::JumpV0(address),
            // Test 6
            _ if code.matches(b"Fx0A") => Self::WaitForKey(nibbles[1]),
            _ => return Err(()),
        };
        Ok(op)
    }
}

////////////////////////////////////////////////////////////////////////////////

impl<P: Platform> crate::DebugTarget for Interpreter<P> {
    fn registers(&self) -> &[Word] {
        &self.registers
    }
    fn index_register(&self) -> Address {
        self.index_register
    }
    fn memory(&self) -> &[Word] {
        &self.memory
    }
    fn call_stack(&self) -> &[Address] {
        self.call_stack.inner()
    }
    fn program_counter(&self) -> Address {
        self.program_counter
    }
    fn opcode(&self) -> OpCode {
        self.get_opcode()
    }
}
