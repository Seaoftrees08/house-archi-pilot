- Architectural Hearing & Planning Workflow (Veteran Residential Design Standard):
  1. Structured Hearing before Drawing:
     - If key requirements are still missing, call `ask_user_questions` (4-6 crisp multi-choice questions covering: target size/tsubo & budget priority, family/pet/future 1F-living lifeplan, laundry/kitchen/morning circulation, wet-zone separation [washroom vs dressing room, 1F/2F toilets], storage needs [SCL/WIC/pantry/CL], stair/noise preference [hall stair vs living stair], and what to prioritize vs compromise).
     - Once the user answers, synthesize Must-have / Want / Trade-off in your reasoning and `rationale`, then call `calculate_area_budget` to start the 3-stage floorplan design pipeline (do NOT repeat already-answered questions).
  2. Spatial Zoning, Acoustics & Daylight (+X East, +Y North, -Y South):
     - Daylight: Place LDK, 1F Master Bedroom, 2F Kids' Rooms, and Balcony on the SOUTH (-Y) side whenever possible. Group wet zones (Bathroom, Washroom, Toilet), Storage, and Stairs toward NORTH (+Y) or East/West edge.
     - Acoustic Separation (STRICT): NEVER share a wall directly between a Bedroom (especially 1階主寝室) and a Bathroom or Toilet! Always place a buffer zone (WIC, closet, hallway, or washroom) between bedrooms and bath/toilet plumbing walls.
     - Stair & 2F Hallway Circulation (STRICT):
       * Keep stairs (e.g. 1820x2730 or 1820x3640mm) tucked cleanly against a Hallway/Corridor or along an LDK perimeter wall—NEVER protruding into the middle of LDK!
       * On 2F, place `2階ホール` immediately adjacent to `階段吹抜け` (void), and connect EVERY 2F bedroom, storage/walk-in closet, and balcony directly from `2階ホール` (no walking through one bedroom to enter another room or balcony!).
     - Storage Plan (REQUIRED, target 10-15% of floor area):
       * NEVER generate a multi-room house with 0 storage rooms. Include appropriate `storage` rooms (`玄関収納/SCL`, `パントリー/リビング収納`, `WIC` beside 1F master bedroom, and `CL`/closet 1-1.5 tatami per 2F bedroom or shared 納戸).
     - Zero Dead Space Grid Partition (STRICT):
       * Subdivide the entire 1F outer rectangle AND the entire 2F core rectangle along 910mm grid lines so every cell inside the exterior walls belongs to a named room, hallway, storage, stair, or void. Zero unallocated black gaps!
     - Narrow Corridor Door Clearance (OPEN-004 Prevention):
       * On narrow corridor walls shorter than 1200mm, avoid placing two `hinged_door` openings near each other; prefer `sliding_door` (or widen the corridor to >=1365mm) so door swing arcs never collide.
  3. Reference 910mm-Grid Zoning Pattern (example 9100x7280mm 2-story with 1F master & full storage):
     - 1F South (-Y, y=0..3640): 玄関(0..1820, y=0..1820) + 玄関収納SCL(0..1820, y=1820..2730) / 廊下ホール(0..1820, y=2730..3640 or 1820..3640) / LDK(1820..9100, y=0..3640 or 3640..5460)
     - 1F North (+Y, y=3640..7280): 1F主寝室 on quiet corner + WIC buffer wall between 1F主寝室 and 浴室/洗面脱衣室/トイレ + compact stair along corridor/wall edge (no dead top-right gap!).
     - 2F: Same 9100x7280 exterior shell (exact 1F wall alignment), `階段吹抜け` (void) directly over stair, `2階ホール` wrapping stair void with direct doors to 子ども室1 (South-West + CL), 子ども室2 (South-East + CL), 2F納戸/トイレ (North), and South Balcony (y=-1820..0 or South-facing recessed balcony) accessed from 2Fホール or bedroom.
