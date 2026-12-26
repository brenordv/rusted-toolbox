//! mqtt-gui's own sizes. Colors, type roles, and spacing come from `common-gui-rune`.

/// The Port field's width: five digits in `TYPE_BODY` (about 40), the field's insets (about 24),
/// and room to spare, so the longest port shows whole and Host keeps the rest of the row.
pub const PORT_FIELD_WIDTH: f32 = 120.0;

/// The Topic filters editor's height in lines of `TYPE_MONO`: most sessions read one to three
/// filters, and one more line shows that there is room to type. A longer list scrolls inside.
pub const TOPIC_FILTER_LINES: f32 = 4.0;
