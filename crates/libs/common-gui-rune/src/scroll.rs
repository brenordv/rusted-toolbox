//! Where a scroll viewport stands, kept while the viewport is away: one that leaves the window
//! starts at its top when it comes back.

use rune::{El, ScrollPos, Tx};
use std::cell::Cell;
use std::rc::Rc;

/// The offset of one vertical scroll viewport.
#[derive(Clone, Debug, Default)]
pub struct ScrollMemory(Rc<Cell<f32>>);

impl ScrollMemory {
    /// `viewport`, writing here how far it is scrolled down.
    pub fn watch(&self, viewport: El) -> El {
        let offset = Rc::clone(&self.0);
        viewport.on_scroll_offset(move |at: ScrollPos| offset.set(at.offset[1]))
    }

    /// Scrolls the viewport keyed `key` to where it last stood. Works from the handler that
    /// brings the viewport back.
    pub fn restore(&self, key: &str, tx: &mut Tx) {
        tx.scroll_to_instant(key, 0.0, self.0.get());
    }

    /// Goes back to the top, for a viewport whose content is another one now.
    pub fn forget(&self) {
        self.0.set(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_harness::{FRAME, rect, runtime_at, settle};
    use rune::{Cx, Runtime, ScrollSpec, col, el};

    const VIEWPORT: &str = "viewport";
    const CONTENT: &str = "content";

    /// A viewport over content five times its height, which can leave the window.
    #[derive(Default)]
    struct Host {
        scroll: ScrollMemory,
        away: bool,
    }

    fn view(host: &Host, _: &mut Cx<Host>) -> El {
        if host.away {
            return el();
        }
        host.scroll.watch(
            col()
                .key(VIEWPORT)
                .w(100.0)
                .h(100.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(el().key(CONTENT).w(100.0).h(500.0)),
        )
    }

    /// How far down the viewport of `rt` is scrolled.
    fn offset(rt: &Runtime<Host>) -> f32 {
        rect(rt, VIEWPORT)[1] - rect(rt, CONTENT)[1]
    }

    fn scrolled_and_away() -> Runtime<Host> {
        let mut rt = runtime_at(Host::default(), view, (200.0, 200.0));
        rt.wheel(50.0, 50.0, -130.0);
        settle(&mut rt);
        assert_eq!(offset(&rt), 130.0);
        rt.update_if(|host, _| {
            host.away = true;
            true
        });
        settle(&mut rt);
        rt
    }

    #[test]
    fn a_viewport_that_comes_back_is_where_it_was_from_its_first_frame() {
        let mut rt = scrolled_and_away();

        rt.update_if(|host, tx| {
            host.away = false;
            host.scroll.restore(VIEWPORT, tx);
            true
        });
        rt.frame(FRAME);
        let first = offset(&rt);
        settle(&mut rt);

        assert_eq!((first, offset(&rt)), (130.0, 130.0));
    }

    #[test]
    fn a_forgotten_offset_is_the_top() {
        let mut rt = scrolled_and_away();

        rt.update_if(|host, tx| {
            host.away = false;
            host.scroll.forget();
            host.scroll.restore(VIEWPORT, tx);
            true
        });
        settle(&mut rt);

        assert_eq!(offset(&rt), 0.0);
    }
}
