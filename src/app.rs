//! The interactive viewer: the model spinning in the terminal, with keys.
//!
//! The rules for what each key does live in [`Controls`], which knows
//! nothing about terminals and is tested on its own. [`run`] is the thin
//! loop around it: read keys, draw a frame, send the changed cells.

use std::io::{IsTerminal, Write};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::{cursor, execute, terminal};

use crate::camera::View;
use crate::raster::Framebuffer;
use crate::scene::Scene;
use crate::term::Encoder;

/// How fast the model turns by itself: one full turn every ten seconds.
pub const SPIN_DEGREES_PER_SECOND: f32 = 36.0;
/// Frames drawn per second, at most.
const TARGET_FPS: u64 = 30;

/// The keys the viewer understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Quit,
    Left,
    Right,
    Up,
    Down,
    ZoomIn,
    ZoomOut,
    TogglePause,
}

/// The viewer's state between frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Controls {
    pub view: View,
    pub spinning: bool,
    pub quit: bool,
}

impl Controls {
    const TURN_STEP: f32 = 0.13; // about 7.5 degrees per key press
    const TILT_STEP: f32 = 0.09; // about 5 degrees
    const ZOOM_STEP: f32 = 1.1;

    pub fn new(view: View) -> Controls {
        Controls { view: view.clamped(), spinning: true, quit: false }
    }

    pub fn press(&mut self, key: Key) {
        let v = &mut self.view;
        match key {
            Key::Quit => self.quit = true,
            Key::Left => v.yaw -= Self::TURN_STEP,
            Key::Right => v.yaw += Self::TURN_STEP,
            Key::Up => v.pitch += Self::TILT_STEP,
            Key::Down => v.pitch -= Self::TILT_STEP,
            Key::ZoomIn => v.zoom *= Self::ZOOM_STEP,
            Key::ZoomOut => v.zoom /= Self::ZOOM_STEP,
            Key::TogglePause => self.spinning = !self.spinning,
        }
        self.view = self.view.clamped();
    }

    /// Let `seconds` pass: the model turns unless it is paused.
    pub fn advance(&mut self, seconds: f32) {
        if self.spinning {
            let turn = SPIN_DEGREES_PER_SECOND.to_radians() * seconds;
            // Keep the angle small so it stays precise over a long session.
            self.view.yaw = (self.view.yaw + turn).rem_euclid(std::f32::consts::TAU);
        }
    }
}

/// Which viewer key, if any, a keyboard event stands for.
///
/// Windows reports both the press and the release of a key. Only presses
/// (and auto-repeats while a key is held) count, or every key would act
/// twice.
pub fn key_for(event: &KeyEvent) -> Option<Key> {
    if event.kind == KeyEventKind::Release {
        return None;
    }
    if event.modifiers.contains(KeyModifiers::CONTROL) {
        // Raw mode turns off the terminal's own Ctrl-C handling.
        return matches!(event.code, KeyCode::Char('c' | 'C')).then_some(Key::Quit);
    }
    match event.code {
        KeyCode::Char('q' | 'Q') | KeyCode::Esc => Some(Key::Quit),
        KeyCode::Left => Some(Key::Left),
        KeyCode::Right => Some(Key::Right),
        KeyCode::Up => Some(Key::Up),
        KeyCode::Down => Some(Key::Down),
        // '=' is the unshifted '+' key on most keyboards.
        KeyCode::Char('+' | '=') => Some(Key::ZoomIn),
        KeyCode::Char('-' | '_') => Some(Key::ZoomOut),
        KeyCode::Char(' ') => Some(Key::TogglePause),
        _ => None,
    }
}

/// The picture size, in pixels, for a terminal of `columns` x `rows` cells:
/// one pixel per column and two per row.
pub fn picture_size(columns: u16, rows: u16) -> (usize, usize) {
    (columns.max(1) as usize, rows.max(1) as usize * 2)
}

/// Puts the terminal into "application" state and puts it back when
/// dropped, whether the program ends normally, with an error, or by panic.
struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> std::io::Result<TerminalGuard> {
        terminal::enable_raw_mode()?;
        // From here on the guard exists, so a failure below still restores.
        let guard = TerminalGuard;
        execute!(
            std::io::stdout(),
            terminal::EnterAlternateScreen,
            cursor::Hide,
            terminal::Clear(terminal::ClearType::All),
            terminal::SetTitle("terminal-3d-viewer   q quit   arrows rotate   + - zoom   space pause")
        )?;
        Ok(guard)
    }

    fn restore() {
        let _ = execute!(std::io::stdout(), cursor::Show, terminal::LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        TerminalGuard::restore();
    }
}

/// Show the model until the user quits.
pub fn run(scene: &mut Scene, start: View) -> Result<(), String> {
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        return Err("this mode needs a terminal to draw in. \
                    Without one, use --snapshot, --ansi or --bench (see --help)"
            .into());
    }
    // If the program panics, put the terminal back before the message is
    // printed, or it would be lost on the alternate screen.
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        TerminalGuard::restore();
        previous_hook(info);
    }));

    let guard = TerminalGuard::enter().map_err(|e| format!("cannot set up the terminal: {e}"))?;
    let result = frame_loop(scene, start).map_err(|e| format!("terminal error: {e}"));
    drop(guard);
    result
}

fn frame_loop(scene: &mut Scene, start: View) -> std::io::Result<()> {
    let mut stdout = std::io::stdout();
    let mut controls = Controls::new(start);
    let mut encoder = Encoder::new();
    let mut fb = Framebuffer::new(0, 0);
    let mut out = Vec::new();
    let frame_time = Duration::from_millis(1000 / TARGET_FPS);
    let mut last_frame = Instant::now();

    while !controls.quit {
        let frame_start = Instant::now();
        controls.advance((frame_start - last_frame).as_secs_f32());
        last_frame = frame_start;

        // Follow the terminal's size. After a resize the terminal's contents
        // are unknown, so clear it and send the whole frame.
        let (columns, rows) = terminal::size()?;
        let size = picture_size(columns, rows);
        if size != (fb.width, fb.height) {
            fb = Framebuffer::new(size.0, size.1);
            encoder.invalidate();
            execute!(stdout, terminal::Clear(terminal::ClearType::All))?;
        }

        scene.draw(&mut fb, controls.view, 1.0);
        out.clear();
        encoder.encode(&fb, &mut out);
        if !out.is_empty() {
            stdout.write_all(&out)?;
            stdout.flush()?;
        }

        // Handle keys until it is time for the next frame. `poll` waits in
        // whole ticks of the system timer (15.6 ms on Windows), so waiting
        // the full time overshoots: a 33 ms frame took 47 ms, about 21 frames
        // per second. So listen for keys for all but the last tick, then wait
        // out the rest with `sleep`, which is precise.
        loop {
            let wait = frame_time.saturating_sub(frame_start.elapsed());
            if !event::poll(wait.saturating_sub(Duration::from_millis(16)))? {
                std::thread::sleep(frame_time.saturating_sub(frame_start.elapsed()));
                break;
            }
            match event::read()? {
                Event::Key(key) => {
                    if let Some(key) = key_for(&key) {
                        controls.press(key);
                    }
                }
                // Redraw at the new size straight away.
                Event::Resize(..) => break,
                _ => {}
            }
            if controls.quit {
                break;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn keys_map_to_the_documented_actions() {
        assert_eq!(key_for(&press(KeyCode::Char('q'))), Some(Key::Quit));
        assert_eq!(key_for(&press(KeyCode::Left)), Some(Key::Left));
        assert_eq!(key_for(&press(KeyCode::Right)), Some(Key::Right));
        assert_eq!(key_for(&press(KeyCode::Up)), Some(Key::Up));
        assert_eq!(key_for(&press(KeyCode::Down)), Some(Key::Down));
        assert_eq!(key_for(&press(KeyCode::Char('+'))), Some(Key::ZoomIn));
        assert_eq!(key_for(&press(KeyCode::Char('='))), Some(Key::ZoomIn), "+ without shift");
        assert_eq!(key_for(&press(KeyCode::Char('-'))), Some(Key::ZoomOut));
        assert_eq!(key_for(&press(KeyCode::Char(' '))), Some(Key::TogglePause));
        assert_eq!(key_for(&press(KeyCode::Char('x'))), None);
    }

    #[test]
    fn releasing_a_key_does_nothing_but_holding_it_repeats() {
        let mut event = press(KeyCode::Char(' '));
        event.kind = KeyEventKind::Release;
        assert_eq!(key_for(&event), None);
        event.kind = KeyEventKind::Repeat;
        assert_eq!(key_for(&event), Some(Key::TogglePause));
    }

    #[test]
    fn control_c_quits_but_control_with_other_keys_is_ignored() {
        assert_eq!(key_for(&KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)), Some(Key::Quit));
        assert_eq!(key_for(&KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)), None);
    }

    #[test]
    fn space_pauses_and_resumes_the_spin() {
        let mut c = Controls::new(View::default());
        c.advance(1.0);
        let turned = c.view.yaw;
        assert!((turned - 36f32.to_radians()).abs() < 1e-5, "one second turns 36 degrees");
        c.press(Key::TogglePause);
        c.advance(5.0);
        assert_eq!(c.view.yaw, turned, "paused: time passes, the model stays");
        c.press(Key::TogglePause);
        c.advance(1.0);
        assert!(c.view.yaw > turned);
    }

    #[test]
    fn arrows_turn_and_tilt_in_opposite_pairs() {
        let start = View { yaw: 1.0, pitch: 0.2, zoom: 1.0 };
        let mut c = Controls::new(start);
        c.press(Key::Right);
        assert!(c.view.yaw > start.yaw);
        c.press(Key::Left);
        assert!((c.view.yaw - start.yaw).abs() < 1e-6);
        c.press(Key::Up);
        assert!(c.view.pitch > start.pitch, "up shows more of the top");
        c.press(Key::Down);
        assert!((c.view.pitch - start.pitch).abs() < 1e-6);
        assert_eq!(c.view.zoom, 1.0);
    }

    #[test]
    fn zoom_keys_enlarge_and_shrink_within_limits() {
        let mut c = Controls::new(View::default());
        c.press(Key::ZoomIn);
        assert!(c.view.zoom > 1.0);
        c.press(Key::ZoomOut);
        assert!((c.view.zoom - 1.0).abs() < 1e-6);
        for _ in 0..500 {
            c.press(Key::ZoomIn);
            c.press(Key::Up);
        }
        assert_eq!((c.view.zoom, c.view.pitch), (View::MAX_ZOOM, View::MAX_PITCH));
        for _ in 0..500 {
            c.press(Key::ZoomOut);
        }
        assert_eq!(c.view.zoom, View::MIN_ZOOM);
    }

    #[test]
    fn q_ends_the_session() {
        let mut c = Controls::new(View::default());
        assert!(!c.quit);
        c.press(Key::Quit);
        assert!(c.quit);
    }

    #[test]
    fn the_spin_angle_wraps_instead_of_growing_forever() {
        let mut c = Controls::new(View::default());
        for _ in 0..1000 {
            c.advance(1.0);
        }
        assert!((0.0..std::f32::consts::TAU).contains(&c.view.yaw));
    }

    #[test]
    fn a_terminal_cell_is_one_pixel_wide_and_two_tall() {
        assert_eq!(picture_size(200, 60), (200, 120));
        assert_eq!(picture_size(0, 0), (1, 2), "never an empty picture");
    }
}
