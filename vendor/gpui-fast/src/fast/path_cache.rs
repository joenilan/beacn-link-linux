// Modified by Longbridge for gpui-fast.
//! Tessellated paths kept from one build to the next.
//!
//! A path is tessellated into triangles every time it is built, which for a
//! sparkline in every row of a table, a chart's moving averages or a donut is
//! a large part of what painting them costs, though most of them are the same
//! shape as the frame before, or the same shape moved, as a table scrolls.
//!
//! [`build`] tessellates a path relative to its first point and keeps the
//! triangles, keyed by that relative path and by how it is stroked or filled;
//! a path of the same shape built again anywhere reuses them, moved to its
//! first point. Every path is tessellated that way, kept or not, so a path
//! drawn from kept triangles is exactly the path tessellating it again gives.

use std::{cell::RefCell, rc::Rc};

use anyhow::Error;
use collections::FxHashMap;
use lyon::path::PathEvent;

use crate::{Bounds, Path, PathBuilder, PathStyle, Pixels, Point, point, px};

/// How many shapes are kept before the least recently used half is let go.
const KEPT: usize = 2048;
/// Maximum retained key/vertex payload; bookkeeping is additional.
const KEPT_BYTES: usize = 8 * 1024 * 1024;

thread_local! {
    static KEPT_PATHS: RefCell<KeptPaths> = RefCell::new(KeptPaths::default());
}

/// Tessellated shapes, in two generations: those built since the last turn
/// over, and those built before it, which are dropped at the next.
#[derive(Default)]
struct KeptPaths {
    recent: FxHashMap<Vec<u32>, Rc<Path<Pixels>>>,
    older: FxHashMap<Vec<u32>, Rc<Path<Pixels>>>,
    recent_bytes: usize,
    older_bytes: usize,
    #[cfg(feature = "linx-path-probe")]
    hits: usize,
    #[cfg(feature = "linx-path-probe")]
    misses: usize,
}

impl KeptPaths {
    fn get(&mut self, key: &[u32]) -> Option<Rc<Path<Pixels>>> {
        if let Some(path) = self.recent.get(key) {
            #[cfg(feature = "linx-path-probe")]
            { self.hits += 1; }
            return Some(path.clone());
        }
        let Some((key, path)) = self.older.remove_entry(key) else {
            #[cfg(feature = "linx-path-probe")]
            { self.misses += 1; }
            return None;
        };
        #[cfg(feature = "linx-path-probe")]
        { self.hits += 1; }
        self.older_bytes -= entry_bytes(&key, &path);
        self.insert(key, path.clone());
        Some(path)
    }

    fn insert(&mut self, key: Vec<u32>, path: Rc<Path<Pixels>>) {
        let bytes = entry_bytes(&key, &path);
        let budget = byte_budget();
        if budget > 0 && bytes > budget / 2 { return; }
        if self.recent.len() >= KEPT / 2 || (budget > 0 && self.recent_bytes + bytes > budget / 2) {
            self.older = std::mem::take(&mut self.recent);
            self.older_bytes = self.recent_bytes;
            self.recent_bytes = 0;
        }
        self.recent_bytes += bytes;
        debug_assert!(!self.recent.contains_key(&key));
        self.recent.insert(key, path);
    }

}

fn byte_budget() -> usize {
    #[cfg(feature = "linx-path-probe")]
    {
        static BUDGET: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        *BUDGET.get_or_init(|| std::env::var("LINX_PATH_CACHE_BYTES")
            .ok().and_then(|value| value.parse().ok()).unwrap_or(KEPT_BYTES))
    }
    #[cfg(not(feature = "linx-path-probe"))]
    { KEPT_BYTES }
}

/// Diagnostic-only current-thread payload and reuse counters.
#[cfg(feature = "linx-path-probe")]
pub fn probe() -> [usize; 4] {
    KEPT_PATHS.with_borrow(|cache| [cache.recent.len() + cache.older.len(),
        cache.recent_bytes + cache.older_bytes, cache.hits, cache.misses])
}

fn entry_bytes(key: &Vec<u32>, path: &Path<Pixels>) -> usize {
    key.capacity()*size_of::<u32>() + path.vertices.capacity()*size_of::<crate::PathVertex<Pixels>>() + size_of::<Path<Pixels>>()
}
/// Builds `builder` as [`PathBuilder::build`] does, from triangles kept from
/// an earlier path of the same shape where there is one.
#[inline]
pub(crate) fn build(builder: PathBuilder) -> Result<Path<Pixels>, Error> {
    let path = match builder.transform {
        Some(transform) => builder.raw.build().transformed(&transform),
        None => builder.raw.build(),
    };
    let Some(origin) = path.iter().find_map(|event| match event {
        PathEvent::Begin { at } => Some(at),
        _ => None,
    }) else {
        return tessellate(&builder.style, builder.dash_array, &path);
    };
    let relative = path.transformed(&lyon::math::Transform::translation(-origin.x, -origin.y));
    let offset = point(px(origin.x), px(origin.y));

    let key = shape_key(&relative, &builder.style, builder.dash_array.as_deref());
    if let Some(kept) = KEPT_PATHS.with_borrow_mut(|kept| kept.get(&key)) {
        return Ok(moved(&kept, offset));
    }
    let tessellated = tessellate(&builder.style, builder.dash_array, &relative)?;
    let tessellated = Rc::new(tessellated);
    KEPT_PATHS.with_borrow_mut(|kept| kept.insert(key, tessellated.clone()));
    Ok(moved(&tessellated, offset))
}

fn tessellate(
    style: &PathStyle,
    dash_array: Option<Vec<Pixels>>,
    path: &lyon::path::Path,
) -> Result<Path<Pixels>, Error> {
    match style {
        PathStyle::Stroke(options) => PathBuilder::tessellate_stroke(dash_array, path, options),
        PathStyle::Fill(options) => PathBuilder::tessellate_fill(path, options),
    }
}

/// `path`, tessellated at the origin, moved by `offset`, as tessellating it
/// with `build_path` there gives it: starting at its first vertex.
fn moved(path: &Path<Pixels>, offset: Point<Pixels>) -> Path<Pixels> {
    let start = path
        .vertices
        .first()
        .map_or(offset, |vertex| vertex.xy_position + offset);
    let mut moved = Path::new(start);
    moved.vertices = path
        .vertices
        .iter()
        .map(|vertex| {
            let mut vertex = vertex.clone();
            vertex.xy_position = vertex.xy_position + offset;
            vertex
        })
        .collect();
    moved.bounds = Bounds {
        origin: path.bounds.origin + offset,
        size: path.bounds.size,
    };
    moved
}

/// The key a shape is kept by: its events at the origin, and how it is
/// stroked or filled, as bits, so that only the same shape matches.
fn shape_key(
    path: &lyon::path::Path,
    style: &PathStyle,
    dash_array: Option<&[Pixels]>,
) -> Vec<u32> {
    let mut key = Vec::with_capacity(64);
    let mut point = |key: &mut Vec<u32>, point: lyon::math::Point| {
        key.push(point.x.to_bits());
        key.push(point.y.to_bits());
    };
    for event in path.iter() {
        match event {
            PathEvent::Begin { at } => {
                key.push(0);
                point(&mut key, at);
            }
            PathEvent::Line { to, .. } => {
                key.push(1);
                point(&mut key, to);
            }
            PathEvent::Quadratic { ctrl, to, .. } => {
                key.push(2);
                point(&mut key, ctrl);
                point(&mut key, to);
            }
            PathEvent::Cubic {
                ctrl1, ctrl2, to, ..
            } => {
                key.push(3);
                point(&mut key, ctrl1);
                point(&mut key, ctrl2);
                point(&mut key, to);
            }
            PathEvent::End { close, .. } => key.push(4 + close as u32),
        }
    }
    // The options are small and seldom vary; their debug form covers every
    // field without listing them.
    let options = match style {
        PathStyle::Stroke(options) => format!("s{options:?}"),
        PathStyle::Fill(options) => format!("f{options:?}"),
    };
    key.push(u32::MAX);
    key.extend(options.bytes().map(u32::from));
    if let Some(dash_array) = dash_array {
        key.push(u32::MAX - 1);
        key.extend(dash_array.iter().map(|dash| dash.0.to_bits()));
    }
    key
}
