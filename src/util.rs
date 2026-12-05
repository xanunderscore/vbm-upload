use extend::ext;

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
