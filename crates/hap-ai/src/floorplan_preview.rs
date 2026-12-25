//! `hap-ai` 内完結・フォント非依存・決定論的な 2D 平面図 PNG プレビューレンダラ（Slice C）。
//!
//! - `hap-geometry` へ画像/フォント依存を持ち込まず、`hap_validator::geometry` の再エクスポートのみを利用する。
//! - PNG 内の部屋ラベルは内蔵 5×7 ビットマップによる ASCII 短縮記号（`LD`, `BR1`, `ST`, `WC` 等）のみとし、
//!   日本語の部屋名・畳数・寸法は `build_floorplan_legend_text` のテキスト凡例と 1:1 で対応付ける。

use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Write};

use base64::Engine as _;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use hap_model::{
    Floor, OpeningSemanticRole, Point2, ProjectDocument, Room, RoomId, RoomKind, WallRole,
};
use hap_validator::geometry::{
    abs_double_area, classify_opening_semantic_role, compute_fixture_polygons,
    compute_stair_geometry, is_valid_simple_polygon, opening_endpoints,
    opening_exterior_normal_x1000,
};

use crate::ImageAttachment;

pub const PREVIEW_IMAGE_WIDTH: u32 = 640;
pub const PREVIEW_IMAGE_HEIGHT: u32 = 480;
pub const MAX_PREVIEW_FLOORS: usize = 4;
const MAX_DECODE_PNG_PIXELS: u64 = 16_777_216;

const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
const MARGIN_LEFT: i32 = 52;
const MARGIN_RIGHT: i32 = 52;
const MARGIN_TOP: i32 = 52;
const MARGIN_BOTTOM: i32 = 52;

const BG_COLOR: [u8; 3] = [250, 250, 252];
const BORDER_COLOR: [u8; 3] = [100, 116, 139];
const TEXT_COLOR: [u8; 3] = [30, 41, 59];
const MUTED_TEXT_COLOR: [u8; 3] = [71, 85, 105];
const ROAD_BAND_COLOR: [u8; 3] = [254, 243, 199];
const ROAD_BORDER_COLOR: [u8; 3] = [217, 119, 6];
const WALL_EXTERIOR_COLOR: [u8; 3] = [15, 23, 42];
const WALL_LOAD_BEARING_COLOR: [u8; 3] = [51, 65, 85];
const WALL_INTERIOR_COLOR: [u8; 3] = [100, 116, 139];
const STAIR_FILL_COLOR: [u8; 3] = [237, 233, 254];
const STAIR_INCOMING_FILL_COLOR: [u8; 3] = [241, 245, 249];
const STAIR_LINE_COLOR: [u8; 3] = [109, 40, 217];
const STAIR_INCOMING_LINE_COLOR: [u8; 3] = [100, 116, 139];
const FIXTURE_FILL_COLOR: [u8; 3] = [226, 232, 240];
const FIXTURE_LINE_COLOR: [u8; 3] = [71, 85, 105];
const LABEL_BG_COLOR: [u8; 3] = [255, 255, 255];

/// PNG 内 ASCII 短縮記号と日本語部屋情報との 1:1 凡例エントリ。
#[derive(Debug, Clone, PartialEq)]
pub struct FloorLegendEntry {
    pub code: String,
    pub room_name: String,
    pub kind: RoomKind,
    pub tatami: f64,
    pub area_m2: f64,
    pub width_mm: i64,
    pub depth_mm: i64,
}

/// 1 階分のレンダリング済みプレビュー PNG と凡例。
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedFloorPreview {
    pub floor_index: i32,
    pub floor_name: String,
    pub width: u32,
    pub height: u32,
    pub png_bytes: Vec<u8>,
    pub legend: Vec<FloorLegendEntry>,
}

/// 全階プレビュー PNG のバンドル。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FloorplanPreviewBundle {
    pub floors: Vec<RenderedFloorPreview>,
}

impl FloorplanPreviewBundle {
    /// `LlmRequest.image_attachments` にそのまま渡せる Base64 PNG 配列へ変換する。
    pub fn to_image_attachments(&self) -> Vec<ImageAttachment> {
        self.floors
            .iter()
            .map(|f| ImageAttachment {
                mime_type: "image/png".to_string(),
                data_base64: base64::engine::general_purpose::STANDARD.encode(&f.png_bytes),
                label: Some(format!(
                    "{} ({}F) 平面図プレビュー (ASCII短縮記号・凡例はレポート参照)",
                    f.floor_name, f.floor_index
                )),
            })
            .collect()
    }
}

fn room_kind_prefix(kind: RoomKind) -> &'static str {
    match kind {
        RoomKind::Living => "LD",
        RoomKind::Kitchen => "KT",
        RoomKind::Bedroom => "BR",
        RoomKind::Bathroom => "BT",
        RoomKind::Toilet => "WC",
        RoomKind::Washroom => "WS",
        RoomKind::Entrance => "EN",
        RoomKind::Hallway => "HL",
        RoomKind::Storage => "CL",
        RoomKind::Balcony => "BL",
        RoomKind::Void => "VD",
        RoomKind::Other => "OT",
    }
}

fn room_kind_fill_color(kind: RoomKind) -> [u8; 3] {
    match kind {
        RoomKind::Living => [254, 249, 195],
        RoomKind::Kitchen => [255, 237, 213],
        RoomKind::Bedroom => [219, 234, 254],
        RoomKind::Bathroom => [207, 250, 254],
        RoomKind::Toilet => [224, 242, 254],
        RoomKind::Washroom => [224, 247, 250],
        RoomKind::Entrance => [245, 245, 244],
        RoomKind::Hallway => [241, 245, 249],
        RoomKind::Storage => [229, 231, 235],
        RoomKind::Balcony => [220, 252, 231],
        RoomKind::Void => [248, 250, 252],
        RoomKind::Other => [243, 244, 246],
    }
}

fn effective_room_kind(room: &Room) -> RoomKind {
    if room.is_void {
        RoomKind::Void
    } else {
        room.kind
    }
}

fn incoming_stairs_for_floor<'a>(
    doc: &'a ProjectDocument,
    floor: &Floor,
) -> Vec<&'a hap_model::Stair> {
    doc.building
        .floors
        .iter()
        .filter(|f| f.id != floor.id)
        .flat_map(|f| f.stairs.iter())
        .filter(|s| s.to_floor == floor.id)
        .collect()
}

/// 同一階内の各部屋へ、重複のない決定論的 ASCII 短縮記号を割り当てる。
///
/// 同種部屋が 1 室のみならサフィックスなし（例: `LD`, `EN`, `WC`）、
/// 2 室以上ある場合は出現順に `1`, `2`, ... を付加する（例: `BR1`, `BR2`, `CL1`, `CL2`）。
pub fn assign_floor_room_codes(floor: &Floor) -> Vec<(RoomId, String)> {
    let mut totals: HashMap<&'static str, usize> = HashMap::new();
    for r in &floor.rooms {
        *totals
            .entry(room_kind_prefix(effective_room_kind(r)))
            .or_insert(0) += 1;
    }
    let mut seen: HashMap<&'static str, usize> = HashMap::new();
    let mut out = Vec::with_capacity(floor.rooms.len());
    for r in &floor.rooms {
        let prefix = room_kind_prefix(effective_room_kind(r));
        let total = totals.get(prefix).copied().unwrap_or(1);
        let code = if total > 1 {
            let idx = seen.entry(prefix).or_insert(0);
            *idx += 1;
            format!("{prefix}{idx}")
        } else {
            prefix.to_string()
        };
        out.push((r.id, code));
    }
    out
}

fn polygon_bbox_wh(poly: &[Point2]) -> Option<(i64, i64)> {
    let min_x = poly.iter().map(|p| p.x.0).min()?;
    let max_x = poly.iter().map(|p| p.x.0).max()?;
    let min_y = poly.iter().map(|p| p.y.0).min()?;
    let max_y = poly.iter().map(|p| p.y.0).max()?;
    if max_x <= min_x || max_y <= min_y {
        return None;
    }
    Some((max_x - min_x, max_y - min_y))
}

fn build_floor_legend(floor: &Floor) -> Vec<FloorLegendEntry> {
    let codes = assign_floor_room_codes(floor);
    let mut entries = Vec::with_capacity(floor.rooms.len());
    for (room, (_, code)) in floor.rooms.iter().zip(codes) {
        if !is_valid_simple_polygon(&room.polygon) {
            continue;
        }
        let area_m2 = abs_double_area(&room.polygon) as f64 / 2_000_000.0;
        let tatami = area_m2 / 1.6562;
        let (width_mm, depth_mm) = polygon_bbox_wh(&room.polygon).unwrap_or((0, 0));
        entries.push(FloorLegendEntry {
            code,
            room_name: room.name.clone(),
            kind: effective_room_kind(room),
            tatami,
            area_m2,
            width_mm,
            depth_mm,
        });
    }
    entries
}

/// PNG をエンコードせずに、全階の ASCII 短縮記号 ↔ 日本語部屋名・畳数・寸法の 1:1 凡例テキストを生成する。
pub fn build_floorplan_legend_text(doc: &ProjectDocument) -> String {
    let mut out = String::new();
    let mut rendered_floors = 0usize;
    for floor in &doc.building.floors {
        if rendered_floors >= MAX_PREVIEW_FLOORS {
            break;
        }
        let incoming = incoming_stairs_for_floor(doc, floor);
        if collect_floor_bounds(floor, &incoming).is_none() {
            continue;
        }
        let legend = build_floor_legend(floor);
        rendered_floors += 1;
        out.push_str(&format!("  [{} ({}F)]\n", floor.name, floor.floor_index));
        for e in &legend {
            out.push_str(&format!(
                "    - {} = {} ({:?}, {:.1}畳, {:.2}m², {}×{}mm)\n",
                e.code, e.room_name, e.kind, e.tatami, e.area_m2, e.width_mm, e.depth_mm
            ));
        }
        if !floor.stairs.is_empty() {
            out.push_str("    - UP = 階段（昇り口/自階階段）\n");
        }
        if !incoming.is_empty() {
            out.push_str("    - DN = 階段（下階からの到達）\n");
        }
    }
    if out.is_empty() {
        return String::new();
    }
    format!("PNG Image Legend (ASCII Code -> Room):\n{out}")
}

fn road_side_labels(doc: &ProjectDocument) -> BTreeSet<&'static str> {
    let mut sides = BTreeSet::new();
    let b = &doc.site.boundary;
    if b.len() < 3 {
        return sides;
    }
    let mut cx = 0_i128;
    let mut cy = 0_i128;
    for p in b {
        cx += p.x.0 as i128;
        cy += p.y.0 as i128;
    }
    let n = b.len() as i128;
    let cx = cx / n;
    let cy = cy / n;
    for edge in &doc.site.road_edges {
        if let (Some(a), Some(c)) = (
            b.get(edge.edge_index),
            b.get((edge.edge_index + 1) % b.len()),
        ) {
            let mx = (a.x.0 as i128 + c.x.0 as i128) / 2;
            let my = (a.y.0 as i128 + c.y.0 as i128) / 2;
            let dx = mx - cx;
            let dy = my - cy;
            if dx.abs() >= dy.abs() {
                sides.insert(if dx >= 0 { "E" } else { "W" });
            } else {
                sides.insert(if dy >= 0 { "N" } else { "S" });
            }
        }
    }
    sides
}

#[derive(Clone, Copy)]
struct WorldTransform {
    min_x: f64,
    max_y: f64,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
}

impl WorldTransform {
    fn from_bounds(min_x: i64, min_y: i64, max_x: i64, max_y: i64, img_w: u32, img_h: u32) -> Self {
        let world_w = (max_x - min_x).max(1) as f64;
        let world_h = (max_y - min_y).max(1) as f64;
        let avail_w = (img_w as i32 - MARGIN_LEFT - MARGIN_RIGHT).max(1) as f64;
        let avail_h = (img_h as i32 - MARGIN_TOP - MARGIN_BOTTOM).max(1) as f64;
        let scale = (avail_w / world_w).min(avail_h / world_h);
        let draw_w = world_w * scale;
        let draw_h = world_h * scale;
        let offset_x = MARGIN_LEFT as f64 + (avail_w - draw_w) * 0.5;
        let offset_y = MARGIN_TOP as f64 + (avail_h - draw_h) * 0.5;
        Self {
            min_x: min_x as f64,
            max_y: max_y as f64,
            scale,
            offset_x,
            offset_y,
        }
    }

    fn to_px(self, p: Point2) -> (i32, i32) {
        let x = self.offset_x + (p.x.0 as f64 - self.min_x) * self.scale;
        let y = self.offset_y + (self.max_y - p.y.0 as f64) * self.scale;
        (x.round() as i32, y.round() as i32)
    }
}

struct RgbCanvas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl RgbCanvas {
    fn new(width: u32, height: u32, bg: [u8; 3]) -> Self {
        let count = (width as usize) * (height as usize);
        let mut pixels = Vec::with_capacity(count * 3);
        for _ in 0..count {
            pixels.extend_from_slice(&bg);
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    #[inline]
    fn set_pixel(&mut self, x: i32, y: i32, color: [u8; 3]) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 3;
        self.pixels[idx] = color[0];
        self.pixels[idx + 1] = color[1];
        self.pixels[idx + 2] = color[2];
    }

    fn fill_rect(&mut self, x0: i32, y0: i32, w: i32, h: i32, color: [u8; 3]) {
        if w <= 0 || h <= 0 {
            return;
        }
        let xs = x0.max(0);
        let ys = y0.max(0);
        let xe = (x0 + w).min(self.width as i32);
        let ye = (y0 + h).min(self.height as i32);
        for y in ys..ye {
            for x in xs..xe {
                self.set_pixel(x, y, color);
            }
        }
    }

    fn draw_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, thickness: i32, color: [u8; 3]) {
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let mut x = x0;
        let mut y = y0;
        let r_min = -(thickness / 2);
        let r_max = r_min + thickness.max(1);
        loop {
            if thickness <= 1 {
                self.set_pixel(x, y, color);
            } else {
                for oy in r_min..r_max {
                    for ox in r_min..r_max {
                        self.set_pixel(x + ox, y + oy, color);
                    }
                }
            }
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    fn draw_dashed_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3]) {
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let mut x = x0;
        let mut y = y0;
        let mut step = 0i32;
        loop {
            if (step / 4) % 2 == 0 {
                self.set_pixel(x, y, color);
            }
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
            step += 1;
        }
    }

    fn fill_polygon(&mut self, pts: &[(i32, i32)], color: [u8; 3], hatch: PolygonHatch) {
        if pts.len() < 3 {
            return;
        }
        let min_y = pts.iter().map(|p| p.1).min().unwrap_or(0).max(0);
        let max_y = pts
            .iter()
            .map(|p| p.1)
            .max()
            .unwrap_or(0)
            .min(self.height as i32 - 1);
        let mut xs = Vec::with_capacity(pts.len());
        for y in min_y..=max_y {
            xs.clear();
            let yf = y as f64 + 0.5;
            for i in 0..pts.len() {
                let (x1, y1) = pts[i];
                let (x2, y2) = pts[(i + 1) % pts.len()];
                if (y1 as f64 <= yf && y2 as f64 > yf) || (y2 as f64 <= yf && y1 as f64 > yf) {
                    let t = (yf - y1 as f64) / (y2 as f64 - y1 as f64);
                    xs.push(x1 as f64 + t * (x2 as f64 - x1 as f64));
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            for pair in xs.as_chunks::<2>().0 {
                let start = (pair[0].ceil() as i32).max(0);
                let end = (pair[1].floor() as i32).min(self.width as i32 - 1);
                for x in start..=end {
                    let pixel_color = match hatch {
                        PolygonHatch::None => color,
                        PolygonHatch::Diagonal if (x + y).rem_euclid(8) == 0 => [134, 239, 172],
                        PolygonHatch::Cross
                            if (x + y).rem_euclid(12) == 0 || (x - y).rem_euclid(12) == 0 =>
                        {
                            [203, 213, 225]
                        }
                        _ => color,
                    };
                    self.set_pixel(x, y, pixel_color);
                }
            }
        }
    }

    fn stroke_polygon(&mut self, pts: &[(i32, i32)], thickness: i32, color: [u8; 3]) {
        if pts.len() < 2 {
            return;
        }
        for i in 0..pts.len() {
            let (x0, y0) = pts[i];
            let (x1, y1) = pts[(i + 1) % pts.len()];
            self.draw_line(x0, y0, x1, y1, thickness, color);
        }
    }

    fn draw_text_centered(
        &mut self,
        cx: i32,
        cy: i32,
        text: &str,
        scale: i32,
        color: [u8; 3],
        bg: Option<[u8; 3]>,
    ) {
        let len = text.chars().count() as i32;
        if len == 0 {
            return;
        }
        let s = scale.max(1);
        let tw = len * 6 * s - s;
        let th = 7 * s;
        let x0 = cx - tw / 2;
        let y0 = cy - th / 2;
        if let Some(bg_col) = bg {
            self.fill_rect(x0 - 2, y0 - 1, tw + 4, th + 2, bg_col);
        }
        self.draw_text(x0, y0, text, s, color);
    }

    fn draw_text(&mut self, x0: i32, y0: i32, text: &str, scale: i32, color: [u8; 3]) {
        let s = scale.max(1);
        let mut cursor_x = x0;
        for ch in text.chars() {
            let glyph = glyph_5x7(ch.to_ascii_uppercase());
            for (row_idx, &bits) in glyph.iter().enumerate() {
                for col_idx in 0..5 {
                    if (bits >> (4 - col_idx)) & 1 == 1 {
                        self.fill_rect(
                            cursor_x + col_idx * s,
                            y0 + row_idx as i32 * s,
                            s,
                            s,
                            color,
                        );
                    }
                }
            }
            cursor_x += 6 * s;
        }
    }
}

#[derive(Clone, Copy)]
enum PolygonHatch {
    None,
    Diagonal,
    Cross,
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        '-' => [
            0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ],
        '+' => [
            0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000,
        ],
        '/' => [
            0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000,
        ],
        ':' => [
            0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000,
        ],
        '.' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100,
        ],
        '(' => [
            0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010,
        ],
        ')' => [
            0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000,
        ],
        '=' => [
            0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000,
        ],
        '_' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111,
        ],
        ' ' => [0; 7],
        _ => [0; 7],
    }
}

/// ポリゴン内部に確実に収まるラベル中心点を求める（L字部屋対応：スキャンライン最長内部区間の中点）。
fn polygon_label_center_px(pts: &[(i32, i32)]) -> (i32, i32) {
    if pts.len() < 3 {
        return (0, 0);
    }
    let min_y = pts.iter().map(|p| p.1).min().unwrap_or(0);
    let max_y = pts.iter().map(|p| p.1).max().unwrap_or(0);
    let mid_y = (min_y + max_y) / 2;
    let candidate_ys = [
        mid_y,
        min_y + (max_y - min_y) / 3,
        min_y + (max_y - min_y) * 2 / 3,
    ];
    let mut best_len = -1.0_f64;
    let mut best_pt = None;
    let mut xs = Vec::with_capacity(pts.len());
    for y in candidate_ys {
        xs.clear();
        let yf = y as f64 + 0.5;
        for i in 0..pts.len() {
            let (x1, y1) = pts[i];
            let (x2, y2) = pts[(i + 1) % pts.len()];
            if (y1 as f64 <= yf && y2 as f64 > yf) || (y2 as f64 <= yf && y1 as f64 > yf) {
                let t = (yf - y1 as f64) / (y2 as f64 - y1 as f64);
                xs.push(x1 as f64 + t * (x2 as f64 - x1 as f64));
            }
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        for pair in xs.as_chunks::<2>().0 {
            let span = pair[1] - pair[0];
            if span > best_len {
                best_len = span;
                best_pt = Some((((pair[0] + pair[1]) * 0.5).round() as i32, y));
            }
        }
    }
    if let Some(p) = best_pt {
        return p;
    }
    let sx: i64 = pts.iter().map(|p| p.0 as i64).sum();
    let sy: i64 = pts.iter().map(|p| p.1 as i64).sum();
    (
        (sx / pts.len() as i64) as i32,
        (sy / pts.len() as i64) as i32,
    )
}

fn collect_floor_bounds(
    floor: &Floor,
    incoming_stairs: &[&hap_model::Stair],
) -> Option<(i64, i64, i64, i64)> {
    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;
    let mut extend = |p: Point2| {
        min_x = min_x.min(p.x.0);
        min_y = min_y.min(p.y.0);
        max_x = max_x.max(p.x.0);
        max_y = max_y.max(p.y.0);
    };
    for r in &floor.rooms {
        for &p in &r.polygon {
            extend(p);
        }
    }
    for w in &floor.walls {
        extend(w.start);
        extend(w.end);
    }
    for s in floor.stairs.iter().chain(incoming_stairs.iter().copied()) {
        for &p in &s.footprint {
            extend(p);
        }
    }
    for fx in &floor.fixtures {
        let geom = compute_fixture_polygons(fx);
        for &p in &geom.polygon {
            extend(p);
        }
        for sub in &geom.secondary_polygons {
            for &p in sub {
                extend(p);
            }
        }
    }
    if min_x < max_x && min_y < max_y {
        Some((min_x, min_y, max_x, max_y))
    } else {
        None
    }
}

fn draw_road_banners(canvas: &mut RgbCanvas, roads: &BTreeSet<&'static str>) {
    let w = canvas.width as i32;
    let h = canvas.height as i32;
    if roads.contains("N") {
        canvas.fill_rect(
            MARGIN_LEFT,
            26,
            w - MARGIN_LEFT - MARGIN_RIGHT,
            14,
            ROAD_BAND_COLOR,
        );
        canvas.draw_line(MARGIN_LEFT, 40, w - MARGIN_RIGHT, 40, 1, ROAD_BORDER_COLOR);
        canvas.draw_text_centered(w / 2, 33, "N ROAD", 1, ROAD_BORDER_COLOR, None);
    }
    if roads.contains("S") {
        canvas.fill_rect(
            MARGIN_LEFT,
            h - 40,
            w - MARGIN_LEFT - MARGIN_RIGHT,
            14,
            ROAD_BAND_COLOR,
        );
        canvas.draw_line(
            MARGIN_LEFT,
            h - 40,
            w - MARGIN_RIGHT,
            h - 40,
            1,
            ROAD_BORDER_COLOR,
        );
        canvas.draw_text_centered(w / 2, h - 33, "S ROAD", 1, ROAD_BORDER_COLOR, None);
    }
    if roads.contains("W") {
        canvas.fill_rect(
            10,
            MARGIN_TOP,
            32,
            h - MARGIN_TOP - MARGIN_BOTTOM,
            ROAD_BAND_COLOR,
        );
        canvas.draw_line(42, MARGIN_TOP, 42, h - MARGIN_BOTTOM, 1, ROAD_BORDER_COLOR);
        canvas.draw_text_centered(26, h / 2, "ROAD", 1, ROAD_BORDER_COLOR, None);
    }
    if roads.contains("E") {
        canvas.fill_rect(
            w - 42,
            MARGIN_TOP,
            32,
            h - MARGIN_TOP - MARGIN_BOTTOM,
            ROAD_BAND_COLOR,
        );
        canvas.draw_line(
            w - 42,
            MARGIN_TOP,
            w - 42,
            h - MARGIN_BOTTOM,
            1,
            ROAD_BORDER_COLOR,
        );
        canvas.draw_text_centered(w - 26, h / 2, "ROAD", 1, ROAD_BORDER_COLOR, None);
    }
}

fn draw_header_and_scale(
    canvas: &mut RgbCanvas,
    doc: &ProjectDocument,
    floor: &Floor,
    tf: &WorldTransform,
) {
    let w = canvas.width as i32;
    let h = canvas.height as i32;
    let title = format!("{}F PLAN", floor.floor_index);
    canvas.draw_text(14, 10, &title, 2, TEXT_COLOR);

    // 北方位矢印（右上）
    let nx = w - 24;
    canvas.draw_line(nx, 28, nx, 12, 2, TEXT_COLOR);
    canvas.draw_line(nx, 12, nx - 4, 17, 1, TEXT_COLOR);
    canvas.draw_line(nx, 12, nx + 4, 17, 1, TEXT_COLOR);
    canvas.draw_text_centered(nx, 35, "N", 1, TEXT_COLOR, None);

    // スケールバー（左下: 1 モジュール pitch）
    let pitch = doc.building.module_grid.pitch_mm().0.max(100);
    let bar_px = ((pitch as f64) * tf.scale).round() as i32;
    if bar_px >= 12 {
        let bx = 16;
        let by = h - 14;
        canvas.draw_line(bx, by, bx + bar_px, by, 2, MUTED_TEXT_COLOR);
        canvas.draw_line(bx, by - 4, bx, by + 2, 1, MUTED_TEXT_COLOR);
        canvas.draw_line(
            bx + bar_px,
            by - 4,
            bx + bar_px,
            by + 2,
            1,
            MUTED_TEXT_COLOR,
        );
        canvas.draw_text(
            bx + bar_px + 6,
            by - 4,
            &format!("{pitch}MM"),
            1,
            MUTED_TEXT_COLOR,
        );
    }
}

fn draw_stair(
    canvas: &mut RgbCanvas,
    tf: &WorldTransform,
    stair: &hap_model::Stair,
    is_incoming: bool,
) {
    let geom = compute_stair_geometry(stair);
    let fill = if is_incoming {
        STAIR_INCOMING_FILL_COLOR
    } else {
        STAIR_FILL_COLOR
    };
    let line = if is_incoming {
        STAIR_INCOMING_LINE_COLOR
    } else {
        STAIR_LINE_COLOR
    };
    let fp_px: Vec<(i32, i32)> = stair.footprint.iter().map(|&p| tf.to_px(p)).collect();
    canvas.fill_polygon(&fp_px, fill, PolygonHatch::None);
    for landing in &geom.landing_polygons {
        let lp: Vec<(i32, i32)> = landing.iter().map(|&p| tf.to_px(p)).collect();
        canvas.fill_polygon(&lp, [243, 244, 246], PolygonHatch::None);
        canvas.stroke_polygon(&lp, 1, line);
    }
    for tread in &geom.tread_lines {
        let (x0, y0) = tf.to_px(tread.segment.start);
        let (x1, y1) = tf.to_px(tread.segment.end);
        if !is_incoming && tread.is_above_cut {
            canvas.draw_dashed_line(x0, y0, x1, y1, line);
        } else {
            canvas.draw_line(x0, y0, x1, y1, 1, line);
        }
    }
    if let Some(div) = geom.center_divider {
        let (x0, y0) = tf.to_px(div.start);
        let (x1, y1) = tf.to_px(div.end);
        canvas.draw_line(x0, y0, x1, y1, 2, line);
    }
    if !is_incoming && let Some(cut) = geom.cut_line {
        let (x0, y0) = tf.to_px(cut.start);
        let (x1, y1) = tf.to_px(cut.end);
        canvas.draw_line(x0, y0, x1, y1, 2, [220, 38, 38]);
    }
    canvas.stroke_polygon(&fp_px, 1, line);
    let (lx, ly) = tf.to_px(if is_incoming {
        geom.dn_label_pos
    } else {
        geom.up_label_pos
    });
    let lbl = if is_incoming { "DN" } else { "UP" };
    canvas.draw_text_centered(lx, ly, lbl, 1, line, Some(LABEL_BG_COLOR));
}

fn draw_openings(canvas: &mut RgbCanvas, tf: &WorldTransform, floor: &Floor) {
    for op in &floor.openings {
        let Some(wall) = floor.walls.iter().find(|w| w.id == op.wall_id) else {
            continue;
        };
        let (p0, p1) = opening_endpoints(wall, op);
        let (x0, y0) = tf.to_px(p0);
        let (x1, y1) = tf.to_px(p1);
        let role = classify_opening_semantic_role(floor, wall, op);

        // 壁を背景色で欠き込む
        canvas.draw_line(x0, y0, x1, y1, 5, BG_COLOR);

        match role {
            OpeningSemanticRole::EntranceDoor => {
                canvas.draw_line(x0, y0, x1, y1, 3, [217, 119, 6]);
                if let Some(n) = opening_exterior_normal_x1000(floor, wall, op) {
                    let mx = (x0 + x1) / 2;
                    let my = (y0 + y1) / 2;
                    let ox = mx + (n.x.0 as f64 / 1000.0 * 10.0).round() as i32;
                    let oy = my - (n.y.0 as f64 / 1000.0 * 10.0).round() as i32;
                    canvas.draw_line(ox, oy, mx, my, 2, [217, 119, 6]);
                }
            }
            OpeningSemanticRole::ServiceDoor => {
                canvas.draw_line(x0, y0, x1, y1, 3, [234, 88, 12]);
            }
            OpeningSemanticRole::InteriorDoor => {
                canvas.draw_line(x0, y0, x1, y1, 2, [147, 51, 234]);
            }
            OpeningSemanticRole::SweepWindow => {
                canvas.draw_line(x0, y0, x1, y1, 3, [6, 182, 212]);
            }
            OpeningSemanticRole::WaistWindow
            | OpeningSemanticRole::HighSideWindow
            | OpeningSemanticRole::FixedWindow => {
                canvas.draw_line(x0, y0, x1, y1, 2, [37, 99, 235]);
            }
        }
    }
}

fn render_single_floor(doc: &ProjectDocument, floor: &Floor) -> Option<RenderedFloorPreview> {
    let incoming_stairs = incoming_stairs_for_floor(doc, floor);
    let (min_x, min_y, max_x, max_y) = collect_floor_bounds(floor, &incoming_stairs)?;
    let tf = WorldTransform::from_bounds(
        min_x,
        min_y,
        max_x,
        max_y,
        PREVIEW_IMAGE_WIDTH,
        PREVIEW_IMAGE_HEIGHT,
    );
    let mut canvas = RgbCanvas::new(PREVIEW_IMAGE_WIDTH, PREVIEW_IMAGE_HEIGHT, BG_COLOR);
    let roads = road_side_labels(doc);
    draw_header_and_scale(&mut canvas, doc, floor, &tf);
    draw_road_banners(&mut canvas, &roads);

    // 1. 部屋ポリゴン
    let codes = assign_floor_room_codes(floor);
    let mut label_positions: Vec<((i32, i32), String)> = Vec::new();
    for (room, (_, code)) in floor.rooms.iter().zip(codes) {
        if !is_valid_simple_polygon(&room.polygon) {
            continue;
        }
        let pts: Vec<(i32, i32)> = room.polygon.iter().map(|&p| tf.to_px(p)).collect();
        let kind = effective_room_kind(room);
        let hatch = match kind {
            RoomKind::Balcony => PolygonHatch::Diagonal,
            RoomKind::Void => PolygonHatch::Cross,
            _ => PolygonHatch::None,
        };
        canvas.fill_polygon(&pts, room_kind_fill_color(kind), hatch);
        canvas.stroke_polygon(&pts, 1, BORDER_COLOR);
        label_positions.push((polygon_label_center_px(&pts), code));
    }

    // 2. 住宅設備
    for fx in &floor.fixtures {
        let geom = compute_fixture_polygons(fx);
        let pts: Vec<(i32, i32)> = geom.polygon.iter().map(|&p| tf.to_px(p)).collect();
        canvas.fill_polygon(&pts, FIXTURE_FILL_COLOR, PolygonHatch::None);
        canvas.stroke_polygon(&pts, 1, FIXTURE_LINE_COLOR);
        for sub in &geom.secondary_polygons {
            let sp: Vec<(i32, i32)> = sub.iter().map(|&p| tf.to_px(p)).collect();
            canvas.fill_polygon(&sp, FIXTURE_FILL_COLOR, PolygonHatch::None);
            canvas.stroke_polygon(&sp, 1, FIXTURE_LINE_COLOR);
        }
    }

    // 3. 階段（到達階段 -> 自階階段）
    for s in &incoming_stairs {
        draw_stair(&mut canvas, &tf, s, true);
    }
    for s in &floor.stairs {
        draw_stair(&mut canvas, &tf, s, false);
    }

    // 4. 壁
    for wall in &floor.walls {
        let (x0, y0) = tf.to_px(wall.start);
        let (x1, y1) = tf.to_px(wall.end);
        let (thickness, color) = match wall.role {
            WallRole::Exterior => (4, WALL_EXTERIOR_COLOR),
            WallRole::InteriorPartition if wall.is_load_bearing => (3, WALL_LOAD_BEARING_COLOR),
            WallRole::InteriorPartition => (2, WALL_INTERIOR_COLOR),
        };
        canvas.draw_line(x0, y0, x1, y1, thickness, color);
    }

    // 5. 開口部（壁欠き込み + 7種描き分け）
    draw_openings(&mut canvas, &tf, floor);

    // 6. 部屋 ASCII ラベル（最前面・白小背景）
    for ((lx, ly), code) in label_positions {
        canvas.draw_text_centered(lx, ly, &code, 1, TEXT_COLOR, Some(LABEL_BG_COLOR));
    }

    let png_bytes = encode_rgb_png(canvas.width, canvas.height, &canvas.pixels);
    let legend = build_floor_legend(floor);
    Some(RenderedFloorPreview {
        floor_index: floor.floor_index,
        floor_name: floor.name.clone(),
        width: canvas.width,
        height: canvas.height,
        png_bytes,
        legend,
    })
}

/// 建物全体（最大 `MAX_PREVIEW_FLOORS` 階）の簡易 PNG 平面図プレビューバンドルを生成する。
pub fn render_floorplan_preview_bundle(doc: &ProjectDocument) -> FloorplanPreviewBundle {
    let mut floors = Vec::new();
    for floor in &doc.building.floors {
        if floors.len() >= MAX_PREVIEW_FLOORS {
            break;
        }
        if let Some(preview) = render_single_floor(doc, floor) {
            floors.push(preview);
        }
    }
    FloorplanPreviewBundle { floors }
}

/// 標準 IEEE 802.3 CRC-32（PNG チャンク用）。
fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn push_png_chunk(out: &mut Vec<u8>, chunk_type: [u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(&chunk_type);
    crc_input.extend_from_slice(data);
    let crc = crc32_ieee(&crc_input);
    out.extend_from_slice(&crc_input);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn encode_rgb_png(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let row_len = (width as usize) * 3;
    debug_assert_eq!(rgb.len(), row_len * (height as usize));

    let mut raw_scanlines = Vec::with_capacity((row_len + 1) * (height as usize));
    for y in 0..(height as usize) {
        raw_scanlines.push(0u8); // Filter type 0 (None)
        let start = y * row_len;
        raw_scanlines.extend_from_slice(&rgb[start..start + row_len]);
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    let _ = encoder.write_all(&raw_scanlines);
    let compressed = encoder.finish().unwrap_or_default();

    let mut out = Vec::with_capacity(64 + compressed.len());
    out.extend_from_slice(&PNG_SIGNATURE);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 2; // color type: RGB
    ihdr[10] = 0; // compression
    ihdr[11] = 0; // filter
    ihdr[12] = 0; // interlace
    push_png_chunk(&mut out, *b"IHDR", &ihdr);
    push_png_chunk(&mut out, *b"IDAT", &compressed);
    push_png_chunk(&mut out, *b"IEND", &[]);
    out
}

/// 生成した 8bit RGB PNG を検証・デコードする（シグネチャ・CRC-32・IHDR・Zlib 展開・IEND）。
pub fn decode_rgb_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if bytes.len() < 8 || bytes[0..8] != PNG_SIGNATURE {
        return Err("invalid PNG signature".to_string());
    }
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut idat = Vec::new();
    let mut saw_ihdr = false;
    let mut saw_iend = false;

    while pos + 8 <= bytes.len() {
        let len = u32::from_be_bytes(
            bytes[pos..pos + 4]
                .try_into()
                .map_err(|_| "truncated chunk length".to_string())?,
        ) as usize;
        let type_start = pos
            .checked_add(4)
            .ok_or_else(|| "truncated PNG chunk".to_string())?;
        let data_start = type_start
            .checked_add(4)
            .ok_or_else(|| "truncated PNG chunk".to_string())?;
        let data_end = data_start
            .checked_add(len)
            .ok_or_else(|| "truncated PNG chunk".to_string())?;
        let chunk_end = data_end
            .checked_add(4)
            .ok_or_else(|| "truncated PNG chunk".to_string())?;
        if chunk_end > bytes.len() {
            return Err("truncated PNG chunk".to_string());
        }
        let chunk_type: [u8; 4] = bytes[type_start..data_start]
            .try_into()
            .map_err(|_| "invalid chunk type".to_string())?;
        let type_and_data = &bytes[type_start..data_end];
        let data = &bytes[data_start..data_end];
        let expected_crc = u32::from_be_bytes(
            bytes[data_end..chunk_end]
                .try_into()
                .map_err(|_| "truncated crc".to_string())?,
        );
        let actual_crc = crc32_ieee(type_and_data);
        if actual_crc != expected_crc {
            return Err(format!(
                "CRC mismatch for chunk {:?}: expected {expected_crc:#x}, got {actual_crc:#x}",
                std::str::from_utf8(&chunk_type)
            ));
        }
        pos = chunk_end;

        match &chunk_type {
            b"IHDR" => {
                if data.len() != 13 {
                    return Err("invalid IHDR length".to_string());
                }
                width = u32::from_be_bytes(data[0..4].try_into().unwrap());
                height = u32::from_be_bytes(data[4..8].try_into().unwrap());
                if width == 0 || height == 0 {
                    return Err("PNG dimensions must be positive".to_string());
                }
                let total_pixels = (width as u64)
                    .checked_mul(height as u64)
                    .ok_or_else(|| "PNG dimensions overflow".to_string())?;
                if total_pixels > MAX_DECODE_PNG_PIXELS {
                    return Err(format!(
                        "PNG pixel count {total_pixels} exceeds limit {MAX_DECODE_PNG_PIXELS}"
                    ));
                }
                if data[8] != 8 || data[9] != 2 {
                    return Err("unsupported PNG bit depth or color type".to_string());
                }
                saw_ihdr = true;
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => {
                saw_iend = true;
                break;
            }
            _ => {}
        }
    }

    if !saw_ihdr || !saw_iend {
        return Err("missing IHDR or IEND chunk".to_string());
    }

    let row_len = (width as usize)
        .checked_mul(3)
        .ok_or_else(|| "PNG row length overflow".to_string())?;
    let scanline_row_len = row_len
        .checked_add(1)
        .ok_or_else(|| "PNG scanline row length overflow".to_string())?;
    let expected_len = scanline_row_len
        .checked_mul(height as usize)
        .ok_or_else(|| "PNG scanline buffer overflow".to_string())?;
    let rgb_len = row_len
        .checked_mul(height as usize)
        .ok_or_else(|| "PNG RGB buffer overflow".to_string())?;

    let decoder = ZlibDecoder::new(idat.as_slice());
    let mut scanlines = Vec::new();
    decoder
        .take((expected_len as u64).saturating_add(1))
        .read_to_end(&mut scanlines)
        .map_err(|e| format!("zlib decode failed: {e}"))?;

    if scanlines.len() != expected_len {
        return Err(format!(
            "unexpected scanline length: expected {expected_len}, got {}",
            scanlines.len()
        ));
    }

    let mut rgb = Vec::with_capacity(rgb_len);
    for y in 0..(height as usize) {
        let start = y * scanline_row_len;
        if scanlines[start] != 0 {
            return Err(format!(
                "unsupported filter byte {} at row {y}",
                scanlines[start]
            ));
        }
        rgb.extend_from_slice(&scanlines[start + 1..start + 1 + row_len]);
    }
    Ok((width, height, rgb))
}
