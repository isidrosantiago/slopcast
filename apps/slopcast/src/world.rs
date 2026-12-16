//! When the world began: the moment the player's character has a place and
//! the game clock has run for two seconds (four checks, 500 ms apart). The
//! radio waits for it before it touches the game's station tables.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

use crate::addr::Addr;

const GET_ENTITY_COORDS: Addr = Addr(0x3c0_9d00);
const VI_GET_CLOCK_EPOCH_SECONDS: Addr = Addr(0x3cd_3220);

static NEXT_MS: AtomicU64 = AtomicU64::new(0);
static STEADY: AtomicU32 = AtomicU32::new(0);
static CLOCK: AtomicU64 = AtomicU64::new(0);
static WORLD: OnceLock<Instant> = OnceLock::new();

/// When the world began, if it has.
pub fn world_began_at() -> Option<Instant> {
    WORLD.get().copied()
}

pub fn set_world_began() {
    let _ = WORLD.set(Instant::now());
}

/// On the hook (a script thread, inside a native call).
pub fn tick(image: usize, original: usize) {
    if world_began_at().is_some() {
        return;
    }
    static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let now = STARTED.get_or_init(Instant::now).elapsed().as_millis() as u64;
    if now < NEXT_MS.load(Ordering::Relaxed) {
        return;
    }
    NEXT_MS.store(now + 500, Ordering::Relaxed);
    // SAFETY: on the script thread inside a native call (hook.rs).
    let me = unsafe { crate::hook::call(original, &[]) };
    if me[0] == 0 {
        STEADY.store(0, Ordering::Relaxed);
        return;
    }
    // SAFETY: as above.
    let (pos, clock) = unsafe { (crate::hook::call(image + GET_ENTITY_COORDS, &[me[0], me[1], 1]), crate::hook::call(image + VI_GET_CLOCK_EPOCH_SECONDS, &[])[0]) };
    let placed = pos[0] != 0 || pos[1] != 0;
    let ran = clock > CLOCK.swap(clock, Ordering::Relaxed);
    if placed && ran {
        if STEADY.fetch_add(1, Ordering::Relaxed) + 1 >= 4 {
            set_world_began();
            tracing::info!("world: began ({} s after the hook's first tick)", now / 1000);
        }
    } else {
        STEADY.store(0, Ordering::Relaxed);
    }
}
