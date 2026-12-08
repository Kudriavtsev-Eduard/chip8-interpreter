use crate::{
    data::Word,
    error::Result,
    image::Image,
    interpreter::{Interpreter, SCREEN_HEIGHT, SCREEN_WIDTH},
    platform::{Key, Platform, Point, Sprite},
};

use core::time::Duration;

////////////////////////////////////////////////////////////////////////////////

#[derive(Clone)]
pub struct FrameBuffer([[bool; SCREEN_WIDTH]; SCREEN_HEIGHT]);

impl Default for FrameBuffer {
    fn default() -> Self {
        Self([[false; SCREEN_WIDTH]; SCREEN_HEIGHT])
    }
}

impl AsRef<[[bool; SCREEN_WIDTH]; SCREEN_HEIGHT]> for FrameBuffer {
    fn as_ref(&self) -> &[[bool; SCREEN_WIDTH]; SCREEN_HEIGHT] {
        &self.0
    }
}

impl FrameBuffer {
    pub fn iter_rows(&self) -> impl Iterator<Item = &[bool; SCREEN_WIDTH]> {
        self.0.iter()
    }
}

////////////////////////////////////////////////////////////////////////////////

pub trait RandomNumberGenerator {
    fn get_random_word(&mut self) -> Word;
}

impl<R: FnMut() -> Word> RandomNumberGenerator for R {
    fn get_random_word(&mut self) -> Word {
        (self)()
    }
}

////////////////////////////////////////////////////////////////////////////////

#[derive(Default, Clone)]
pub struct ManagedPlatform<R: RandomNumberGenerator> {
    rand: R,
    frame_buffer: FrameBuffer,
    delay_timer: Word,
    sound_timer: Word,
    keys: [bool; 16],
    last_released_key: Option<Key>,
    consume_key_waiting: bool,
}

impl<R: RandomNumberGenerator> ManagedPlatform<R> {
    fn set_key(&mut self, key: Key, is_down: bool) {
        if self.keys[key.as_usize()] && !is_down && self.consume_key_waiting {
            self.last_released_key = Some(key);
        }
        self.keys[key.as_usize()] = is_down;
    }

    pub fn decrement_delay_timer(&mut self) {
        self.delay_timer = self.delay_timer.saturating_sub(1);
    }

    pub fn decrement_sound_timer(&mut self) {
        self.sound_timer = self.sound_timer.saturating_sub(1);
    }
}

impl<R: RandomNumberGenerator> Platform for ManagedPlatform<R> {
    fn draw_sprite(&mut self, pos: Point, sprite: Sprite) -> bool {
        let mut overlap = false;
        sprite.iter_pixels().for_each(|point| {
            let x: usize = ((pos.x as usize) % SCREEN_WIDTH) + (point.x as usize);
            let y: usize = ((pos.y as usize) % SCREEN_HEIGHT) + (point.y as usize);
            if x < SCREEN_WIDTH && y < SCREEN_HEIGHT {
                overlap |= self.frame_buffer.0[y][x];
                self.frame_buffer.0[y][x] ^= true;
            }
        });
        overlap
    }

    fn clear_screen(&mut self) {
        self.frame_buffer.0.iter_mut().for_each(|r| r.fill(false))
    }

    fn get_delay_timer(&self) -> Word {
        self.delay_timer
    }

    fn set_delay_timer(&mut self, value: Word) {
        self.delay_timer = value
    }

    fn set_sound_timer(&mut self, value: Word) {
        self.sound_timer = value;
    }

    fn is_key_down(&self, key: Key) -> bool {
        self.keys[key.as_usize()]
    }

    fn consume_key_press(&mut self) -> Option<Key> {
        match self.consume_key_waiting {
            true => {
                let result = self.last_released_key.take();
                if result.is_some() {
                    self.consume_key_waiting = false;
                }
                result
            }
            false => {
                self.last_released_key = None;
                self.consume_key_waiting = true;
                None
            }
        }
    }

    fn get_random_word(&mut self) -> Word {
        self.rand.get_random_word()
    }
}

impl<R: RandomNumberGenerator> ManagedPlatform<R> {
    fn new(rand: R) -> Self {
        Self {
            rand,
            frame_buffer: Default::default(),
            delay_timer: 0,
            sound_timer: 0,
            keys: [false; 16],
            last_released_key: None,
            consume_key_waiting: false,
        }
    }
}

////////////////////////////////////////////////////////////////////////////////
#[derive(Clone)]
pub struct TickTimer {
    tick_duration: Duration,
    duration_remainder: Duration,
}

impl TickTimer {
    pub fn new(tick_duration: Duration) -> Self {
        TickTimer {
            tick_duration,
            duration_remainder: Duration::new(0, 0),
        }
    }

    pub fn pass_duration(&mut self, duration: Duration) -> usize {
        let mut ticks_passed: usize = 0;
        self.duration_remainder += duration;
        while self.duration_remainder >= self.tick_duration {
            self.duration_remainder -= self.tick_duration;
            ticks_passed += 1;
        }
        ticks_passed
    }

    pub fn perform_actions(
        &mut self,
        duration: Duration,
        mut action: impl FnMut() -> Result<()>,
    ) -> Result<()> {
        for _ in 0..self.pass_duration(duration) {
            let result = action();
            if let e @ Err(_) = result {
                return e;
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct ManagedInterpreter<R: RandomNumberGenerator> {
    inner: Interpreter<ManagedPlatform<R>>,
    operation_tick_timer: TickTimer,
    delay_tick_timer: TickTimer,
    sound_tick_timer: TickTimer,
}

impl<R: RandomNumberGenerator> ManagedInterpreter<R> {
    pub const DEFAULT_OPERATION_DURATION: Duration = Duration::from_millis(2);
    pub const DEFAULT_DELAY_TICK_DURATION: Duration = Duration::from_nanos(16666667);
    pub const DEFAULT_SOUND_TICK_DURATION: Duration = Duration::from_nanos(16666667);

    pub fn new(image: impl Image, rand: R) -> Self {
        Self::new_with_durations(
            image,
            rand,
            Self::DEFAULT_OPERATION_DURATION,
            Self::DEFAULT_DELAY_TICK_DURATION,
            Self::DEFAULT_SOUND_TICK_DURATION,
        )
    }

    pub fn new_with_durations(
        image: impl Image,
        rand: R,
        operation_duration: Duration,
        delay_tick_duration: Duration,
        sound_tick_duration: Duration,
    ) -> Self {
        Self {
            inner: Interpreter::new(image, ManagedPlatform::new(rand)),
            operation_tick_timer: TickTimer::new(operation_duration),
            delay_tick_timer: TickTimer::new(delay_tick_duration),
            sound_tick_timer: TickTimer::new(sound_tick_duration),
        }
    }

    pub fn simulate_one_instruction(&mut self) -> Result<()> {
        self.inner.run_next_instruction()
    }

    pub fn simulate_duration(&mut self, duration: Duration) -> Result<()> {
        let number_of_operations = self.operation_tick_timer.pass_duration(duration);
        for _ in 0..number_of_operations {
            let _ = self.delay_tick_timer.perform_actions(
                self.operation_tick_timer.tick_duration,
                || {
                    self.inner.platform_mut().decrement_delay_timer();
                    Ok(())
                },
            );
            let _ = self.sound_tick_timer.perform_actions(
                self.operation_tick_timer.tick_duration,
                || {
                    self.inner.platform_mut().decrement_sound_timer();
                    Ok(())
                },
            );
            match self.inner.run_next_instruction() {
                Ok(_) => {}
                e @ Err(_) => return e,
            };
        }
        Ok(())
    }

    pub fn inner(&self) -> &Interpreter<ManagedPlatform<R>> {
        &self.inner
    }

    pub fn frame_buffer(&self) -> &FrameBuffer {
        &self.inner.platform().frame_buffer
    }

    pub fn set_key_down(&mut self, key: Key, is_down: bool) {
        self.inner.platform_mut().set_key(key, is_down);
    }
}
