//! Kition PDF patch: which character a glyph number is in the common TrueType fonts of office
//! documents. A PDF that shows text by glyph numbers and holds neither the font nor a `ToUnicode` map
//! says no more than those numbers.

/// The characters of the glyphs from [`FIRST`] on, as Arial, Times New Roman and Courier New number them;
/// `\0` where a glyph is no character. The printable ASCII characters come first, each 29 below its
/// code.
const COMMON: &str = concat!(
    " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefg",
    "hijklmnopqrstuvwxyz{|}~ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞",
    "±≤≥¥µ∂∑∏\0∫ªºΩæø¿¡¬√ƒ≈∆«»…ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡∙‚„‰ÂÊÁËÈÍÎÏÌÓÔÒÚÛÙıˆ˜ˉ˘˙",
    "˚¸˝˛ˇŁłŠšŽž¦ÐðÝýÞþ−×¹²³½¼¾₣ĞğİŞşĆćČčđ¯·ĂăĄąĎďĐĘęĚěĹĺĽľĿŀŃńŇňŐőŔŕŘřŚśŢţŤť",
    "ŮůŰűŹźŻżΓΘΦαδεστφ‗‼ⁿ₧←↑→↓↔↕↨∟∩≡⌂⌐⌠⌡─│┌┐└┘├┤┬┴┼═║╒╓╔╕╖╗╘╙╚╛╜╝╞╟╠╡╢╣╤╥╦╧╨╩",
    "╪╫╬▀▄█▌▐░▒▓■▬▲►▼◄○◘◙☺☻☼♀♂♠♣♥♦♪♫Ĳĳŉ′″℅ℓ□▪▫●◦ĀāĈĉĊċĒēĔĕĖėĜĝĠġĢģĤĥĦħĨĩĪīĬĭĮ",
    "įĴĵĶķĸĻļŅņŊŋŌōŎŏŖŗŜŝŦŧŨũŪūŬŭŲųŴŵŶŷſǺǻǼǽǾǿ·ẀẁẂẃẄẅỲỳ‛‾₤℮⅛⅜⅝⅞\0\0΄΅ΆΈΉΊΌΎΏΐΑΒ",
    "ΔΕΖΗΙΚΛΜΝΞΟΠΡΣΤΥΧΨΩΪΫάέήίΰβγζηθικλμνξορςυχψωϊϋόύώЁЂЃЄЅІЇЈЉЊЋЌЎЏАБВГДЕЖЗИ",
    "ЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюяёђѓєѕіїјљњћќўџҐґ―",
    "№π",
);
const FIRST: usize = 3;

/// The fonts that number their glyphs as [`COMMON`] does, and up to which glyph each does.
const FONTS: &[(&str, usize)] = &[
    ("arial", 652),
    ("timesnewroman", 652),
    ("couriernew", 652),
    ("verdana", 286),
    ("tahoma", 286),
    ("georgia", 286),
    ("arialblack", 171),
    ("arialnarrow", 171),
    ("comicsansms", 171),
    ("impact", 171),
    ("trebuchetms", 171),
];

/// The glyphs of Calibri, which has an order of its own: the first of a run, and its characters.
const CALIBRI: &[(usize, &str)] = &[
    (4, "AÀÁ"), (9, "Ä"), (17, "BC"), (21, "Č"), (24, "D"), (28, "EÈÉ"), (32, "Ě"), (38, "FG"),
    (44, "H"), (47, "IÌÍ"), (58, "J"), (60, "K"), (62, "L"), (68, "MN"), (75, "OÒ"), (80, "Ö"),
    (87, "P"), (89, "QR"), (92, "Ř"), (94, "S"), (97, "Š"), (100, "T"), (104, "U"), (109, "Ü"),
    (115, "VW"), (121, "XY"), (124, "Ý"), (127, "Z"), (129, "Ž"), (258, "aàá"), (263, "ä"),
    (268, "ą"), (271, "bcć"), (275, "č"), (282, "d"), (286, "eèé"), (290, "ě"), (295, "ęf"),
    (336, "g"), (346, "h"), (349, "iìí"), (361, "j"), (364, "k"), (367, "l"), (371, "ł"),
    (373, "mn"), (381, "oòó"), (386, "ö"), (393, "p"), (395, "qr"), (398, "ř"), (400, "sś"),
    (403, "š"), (410, "t"), (437, "u"), (442, "ü"), (448, "vw"), (454, "xy"), (457, "ý"),
    (460, "z"), (462, "žż"), (853, ","), (855, ":."), (876, "/"), (878, "-"), (882, "-"),
    (894, "()[]"), (923, "@"), (940, "£"), (1004, "0123456789"), (1081, "%"), (1085, "+-"),
];

/// The character that glyph number `glyph` is in the font named `name`, when that is one of these fonts
/// in any of its styles (`ArialMT`, `Arial,Bold`, `TimesNewRomanPS-BoldMT`).
pub fn character(name: &str, glyph: u32) -> Option<char> {
    let family = family(name);
    let glyph = usize::try_from(glyph).ok()?;
    if family == "calibri" {
        return match glyph {
            1..=3 => Some(' '),
            _ => CALIBRI.iter().find_map(|(first, run)| run.chars().nth(glyph.checked_sub(*first)?)),
        };
    }
    let (_, last) = FONTS.iter().find(|(font, _)| *font == family)?;
    match glyph {
        // The glyphs for the null and the return character, which draw nothing.
        1..FIRST => Some(' '),
        _ if glyph > *last => None,
        _ => COMMON.chars().nth(glyph.checked_sub(FIRST)?).filter(|c| *c != '\0'),
    }
}

/// Whether the glyphs of the font named `name` are known by their numbers.
pub(crate) fn knows(name: &str) -> bool {
    let family = family(name);
    family == "calibri" || FONTS.iter().any(|(font, _)| *font == family)
}

/// The family in a PostScript name, in small letters and without its styles and the maker's mark.
fn family(name: &str) -> String {
    let mut family: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    while let Some(shorter) = ["mt", "ps", "bold", "italic", "oblique", "regular"]
        .iter()
        .find_map(|end| family.strip_suffix(end))
        .filter(|shorter| !shorter.is_empty())
    {
        family.truncate(shorter.len());
    }
    family
}
