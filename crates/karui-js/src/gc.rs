//! SpiderMonkey GC parameters, set process-wide before runtimes are created and applied to each
//! one as it starts ([`apply`]). Nothing is set unless the embedder asks ([`set_default_gc_tuning`]),
//! so `karui-node` and the test suites keep SpiderMonkey's defaults.

use std::sync::OnceLock;

use mozjs::context::RawJSContext;
use mozjs::jsapi::{JSGCParamKey, JS_GetGCParameter, JS_SetGCParameter};

/// GC settings; `None` leaves SpiderMonkey's default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GcTuning {
    /// The largest the nursery grows to (`JSGC_MAX_NURSERY_BYTES`).
    pub max_nursery_bytes: Option<u32>,
    /// How many empty 1 MiB chunks the GC keeps cached (`JSGC_MIN_EMPTY_CHUNK_COUNT`).
    pub min_empty_chunk_count: Option<u32>,
}

impl GcTuning {
    /// A nursery of at most `nursery_mib` MiB and no cached empty chunks.
    pub fn low_memory(nursery_mib: u32) -> GcTuning {
        GcTuning {
            max_nursery_bytes: Some(nursery_mib * 1024 * 1024),
            min_empty_chunk_count: Some(0),
        }
    }
}

/// A GC parameter to read back ([`Runtime::gc_parameter`](crate::Runtime::gc_parameter)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GcKey {
    MaxNurseryBytes,
    MinEmptyChunkCount,
    /// Bytes in use by the GC heap.
    Bytes,
}

impl GcKey {
    fn raw(self) -> JSGCParamKey {
        match self {
            GcKey::MaxNurseryBytes => JSGCParamKey::JSGC_MAX_NURSERY_BYTES,
            GcKey::MinEmptyChunkCount => JSGCParamKey::JSGC_MIN_EMPTY_CHUNK_COUNT,
            GcKey::Bytes => JSGCParamKey::JSGC_BYTES,
        }
    }
}

static DEFAULT: OnceLock<GcTuning> = OnceLock::new();

/// Sets the tuning every runtime created from now on starts with. The first call wins.
pub fn set_default_gc_tuning(tuning: GcTuning) {
    let _ = DEFAULT.set(tuning);
}

pub(crate) unsafe fn parameter(raw: *mut RawJSContext, key: GcKey) -> u32 {
    JS_GetGCParameter(raw, key.raw())
}

/// Applies the default tuning to the runtime of `raw`.
pub(crate) unsafe fn apply(raw: *mut RawJSContext) {
    let Some(tuning) = DEFAULT.get() else { return };
    if let Some(max) = tuning.max_nursery_bytes {
        // A maximum below the minimum is refused, so the minimum comes down first.
        if JS_GetGCParameter(raw, JSGCParamKey::JSGC_MIN_NURSERY_BYTES) > max {
            JS_SetGCParameter(raw, JSGCParamKey::JSGC_MIN_NURSERY_BYTES, max);
        }
        JS_SetGCParameter(raw, JSGCParamKey::JSGC_MAX_NURSERY_BYTES, max);
    }
    if let Some(count) = tuning.min_empty_chunk_count {
        JS_SetGCParameter(raw, JSGCParamKey::JSGC_MIN_EMPTY_CHUNK_COUNT, count);
    }
}
