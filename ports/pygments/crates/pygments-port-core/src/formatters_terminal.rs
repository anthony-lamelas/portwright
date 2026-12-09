//! Data and pure helpers of `pygments.formatters.terminal` / `terminal256`.

/// `TERMINAL_COLORS` rows: (token path, light-background color, dark-background color).
/// An empty path is the root `Token`.
pub const TERMINAL_COLORS: &[(&str, &str, &str)] = &[
    ("", "", ""),
    ("Text.Whitespace", "gray", "brightblack"),
    ("Comment", "gray", "brightblack"),
    ("Comment.Preproc", "cyan", "brightcyan"),
    ("Keyword", "blue", "brightblue"),
    ("Keyword.Type", "cyan", "brightcyan"),
    ("Operator.Word", "magenta", "brightmagenta"),
    ("Name.Builtin", "cyan", "brightcyan"),
    ("Name.Function", "green", "brightgreen"),
    ("Name.Namespace", "_cyan_", "_brightcyan_"),
    ("Name.Class", "_green_", "_brightgreen_"),
    ("Name.Exception", "cyan", "brightcyan"),
    ("Name.Decorator", "brightblack", "gray"),
    ("Name.Variable", "red", "brightred"),
    ("Name.Constant", "red", "brightred"),
    ("Name.Attribute", "cyan", "brightcyan"),
    ("Name.Tag", "brightblue", "brightblue"),
    ("String", "yellow", "yellow"),
    ("Number", "blue", "brightblue"),
    ("Generic.Deleted", "brightred", "brightred"),
    ("Generic.Inserted", "green", "brightgreen"),
    ("Generic.Heading", "**", "**"),
    ("Generic.Subheading", "*magenta*", "*brightmagenta*"),
    ("Generic.Prompt", "**", "**"),
    ("Generic.Error", "brightred", "brightred"),
    ("Error", "_brightred_", "_brightred_"),
];

/// The xterm 256-color table (16 basic, 6x6x6 cube, 24 grays).
#[must_use]
pub fn xterm_colors() -> Vec<(i64, i64, i64)> {
    let mut t: Vec<(i64, i64, i64)> = vec![
        (0x00, 0x00, 0x00),
        (0xcd, 0x00, 0x00),
        (0x00, 0xcd, 0x00),
        (0xcd, 0xcd, 0x00),
        (0x00, 0x00, 0xee),
        (0xcd, 0x00, 0xcd),
        (0x00, 0xcd, 0xcd),
        (0xe5, 0xe5, 0xe5),
        (0x7f, 0x7f, 0x7f),
        (0xff, 0x00, 0x00),
        (0x00, 0xff, 0x00),
        (0xff, 0xff, 0x00),
        (0x5c, 0x5c, 0xff),
        (0xff, 0x00, 0xff),
        (0x00, 0xff, 0xff),
        (0xff, 0xff, 0xff),
    ];
    let range = [0x00, 0x5f, 0x87, 0xaf, 0xd7, 0xff];
    for i in 0..216usize {
        t.push((range[(i / 36) % 6], range[(i / 6) % 6], range[i % 6]));
    }
    for i in 0..24i64 {
        let v = 8 + i * 10;
        t.push((v, v, v));
    }
    t
}

/// Index of the closest of the first 256 table entries (first wins on ties).
/// `None` if the table is too short or the arithmetic overflows.
#[must_use]
pub fn closest_color(table: &[(i64, i64, i64)], r: i64, g: i64, b: i64) -> Option<usize> {
    if table.len() < 256 {
        return None;
    }
    let mut distance: i128 = 257 * 257 * 3;
    let mut found = 0usize;
    for (i, &(tr, tg, tb)) in table.iter().take(256).enumerate() {
        let rd = i128::from(r) - i128::from(tr);
        let gd = i128::from(g) - i128::from(tg);
        let bd = i128::from(b) - i128::from(tb);
        let d = rd * rd + gd * gd + bd * bd;
        if d < distance {
            found = i;
            distance = d;
        }
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_size_and_match() {
        let t = xterm_colors();
        assert_eq!(t.len(), 256);
        assert_eq!(closest_color(&t, 0, 0, 0), Some(0));
        assert_eq!(closest_color(&t, 255, 255, 255), Some(15));
    }
}
