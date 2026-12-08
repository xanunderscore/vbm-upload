use std::cell::Cell;

use extend::ext;
use maud::{Markup, Render, html};

#[ext]
pub impl<'a> &'a str {
    fn try_strip_prefix(self, prefix: &str) -> &'a str {
        self.strip_prefix(prefix).unwrap_or(self)
    }

    fn try_strip_prefix_m(self, prefix: Option<&str>) -> &'a str {
        if let Some(p) = prefix {
            self.try_strip_prefix(p)
        } else {
            self
        }
    }

    fn try_strip_suffix(self, suffix: &str) -> &'a str {
        self.strip_suffix(suffix).unwrap_or(self)
    }
}

struct Interp<A, B> {
    items: Cell<Option<A>>,
    interp: B,
}

impl<A: Render, B: Render, I: IntoIterator<Item = A>> Render for Interp<I, B> {
    fn render(&self) -> Markup {
        let items = self.items.take().expect("render() was called already");
        html! {
            @for (index, item) in items.into_iter().enumerate() {
                @if index > 0 {
                    (&self.interp)
                }
                (item)
            }
        }
    }
}

#[ext(name = RenderExt)]
pub impl<A: Render, B: Render, I: IntoIterator<Item = A>> I {
    fn interp(self, interp: B) -> impl Render {
        Interp {
            items: Cell::new(Some(self)),
            interp,
        }
    }
}
