//! mqtt-gui's own sizes. Colors, type roles, and spacing come from `common-gui-rune`.

use common_gui_rune::tokens::TOOLTIP_MAX_CHARS;

/// The Port field's width: five digits in `TYPE_BODY` (about 40), the field's insets (about 24),
/// and room to spare, so the longest port shows whole and Host keeps the rest of the row.
pub const PORT_FIELD_WIDTH: f32 = 120.0;

/// The Topic filters editor's height in lines of `TYPE_MONO`: most sessions read one to three
/// filters, and one more line shows that there is room to type. A longer list scrolls inside.
pub const TOPIC_FILTER_LINES: f32 = 4.0;

/// The QoS column's width: one digit in `mono` and the header "QoS", with the cell's padding.
///
/// The list's columns are Received 104, Topic, QoS 40, Retained 32, Size 88, and Preview; each
/// width includes its cell's `2 * SPACE_SM` of padding, and a row's `SELECTION_INSET` takes 4 on
/// each side. The fixed ones take 264. At 1280 x 800 with both panes open the content is 636, so
/// 364 is left, and the weights 2 and 3 give Topic 145.6 and Preview 218.4. With [`TOPIC_MIN`] and
/// `COLUMN_PREVIEW_MIN` the columns need 472. At 960 x 600, the smallest window, the content is
/// 376 with both panes open, so Preview is hidden and Topic gets the 104 that is left.
pub const COLUMN_QOS: f32 = 40.0;

/// The narrowest the Topic column gets, which keeps both ends of a topic cut in its middle
/// readable. [`COLUMN_QOS`] has the arithmetic.
pub const TOPIC_MIN: f32 = 80.0;

/// The characters kept at each end of a topic too long for any window: about 3,000 pt of `mono`,
/// and all that a cut topic's tooltip shows.
pub const TOPIC_END: usize = TOOLTIP_MAX_CHARS;

/// The most characters of a topic that go into an accessible label. A topic can be 65,535 bytes,
/// and a screen reader reads a label to its end.
pub const LABEL_TEXT_CUT: usize = 200;

/// The most characters of a topic in the Publish section's status line. At 960 x 600 the content
/// is 696 wide, and the action row's insets, its gap, Cancel, and Publish leave about 480 for the
/// status: about 70 characters of `TYPE_BODY`. The longest line around a topic, "Published
/// 1,000,000 messages to", takes 32, which leaves 38.
pub const STATUS_TOPIC_CUT: usize = 38;

/// The most characters of a topic in a toast: about one line of the card, so the sentence around
/// it stays under the 140 characters after which a toast is cut.
pub const TOAST_TOPIC_CUT: usize = 60;

#[cfg(test)]
mod tests;
