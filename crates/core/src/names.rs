//! Names for files and folders that are safe on Windows, Mac and Linux at the same time.
//!
//! The brain folder travels between different kinds of computers, and its names come from
//! titles that people and agents made up. So a name must not mean anything special on any of
//! these systems, and two names must not differ only in a way that one of them ignores.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use thiserror::Error;

use crate::guard;

/// Longest path that [`check_rel_path`] accepts. Leaves room for the person's own folder in
/// front of it, because many Windows programs stop at 260 characters.
pub const MAX_PATH_BYTES: usize = 200;
/// Most names in one path, counting the folders and the file.
pub const MAX_PATH_LEVELS: usize = 8;

const MAX_SLUG_CHARS: usize = 60;
const MAX_SLUG_BYTES: usize = 120;
/// Only this much of a title is looked at, which bounds the work for a hostile one.
const MAX_TITLE_BYTES: usize = 4000;

/// A letter or digit of any script and all that belongs to it, such as the vowel signs of
/// Hindi and the tone marks of Thai.
static WORD: LazyLock<Regex> = LazyLock::new(|| fixed(r"[\p{L}\p{N}][\p{L}\p{N}\p{M}]*"));
/// One character with its marks. Cutting inside would change what the reader sees.
static CLUSTER: LazyLock<Regex> = LazyLock::new(|| fixed(r"\P{M}\p{M}*"));

fn fixed(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern that the tests use")
}

/// Why a path was refused. The texts are for the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PathProblem {
    #[error("a part of the name is empty")]
    Empty,
    #[error("the name is too long")]
    TooLong,
    #[error("there are too many folders inside each other")]
    TooDeep,
    #[error("the name points to another folder")]
    OtherFolder,
    #[error("the name contains one of the characters \\ : * ? \" < > |, which Windows can't store")]
    BadCharacter,
    #[error("the name contains an invisible character")]
    Invisible,
    #[error("the name ends with a dot or a space, which Windows can't store")]
    BadEnding,
    #[error("Windows keeps this name for itself")]
    Reserved,
    #[error("the name .git is only for Git itself")]
    Git,
}

/// Part of a file name made from a title in any language.
///
/// Letters and digits stay, in lower case, and everything between them becomes one dash. The
/// result is never empty and always passes [`check_rel_path`], also with an ending like `.md`.
/// An accent gives the same name, no matter whether it was typed as a character of its own.
/// Different titles can give the same result, so the caller still has to look for a free name.
pub fn slug(title: &str) -> String {
    let title: String = title[..title.floor_char_boundary(MAX_TITLE_BYTES)]
        .chars()
        .filter(|c| !is_invisible(*c))
        .collect();
    let title = compose(&title.to_lowercase());
    let words: Vec<&str> = WORD.find_iter(&title).map(|word| word.as_str()).collect();
    let name = shorten(&words.join("-")).to_owned();
    if name.is_empty() {
        "untitled".to_owned()
    } else if is_reserved(&name) {
        name + "-1"
    } else {
        name
    }
}

/// Cut to the longest allowed slug: after a whole word if at least half of the room is used
/// then, otherwise inside the word, as in languages without spaces.
fn shorten(name: &str) -> &str {
    let mut chars = 0;
    let mut end = 0;
    for cluster in CLUSTER.find_iter(name) {
        chars += cluster.as_str().chars().count();
        if chars > MAX_SLUG_CHARS || cluster.end() > MAX_SLUG_BYTES {
            break;
        }
        end = cluster.end();
    }
    if end == name.len() {
        return name;
    }
    if end == 0 {
        // One letter with a heap of marks. They can't all stay.
        end = name.floor_char_boundary(MAX_SLUG_CHARS);
    }
    let cut = &name[..end];
    if name[end..].starts_with('-') {
        return cut;
    }
    match cut.rfind('-') {
        Some(dash) if dash >= end / 2 => &cut[..dash],
        _ => cut.trim_end_matches('-'),
    }
}

/// Accept only a harmless path inside a folder, written with forward slashes, that every
/// system stores under exactly this name.
pub fn check_rel_path(path: &str) -> Result<(), PathProblem> {
    if path.len() > MAX_PATH_BYTES {
        return Err(PathProblem::TooLong);
    }
    if path.split('/').count() > MAX_PATH_LEVELS {
        return Err(PathProblem::TooDeep);
    }
    path.split('/').try_for_each(check_part)
}

/// The same for a path in the brain folder. There, a file of a skill has the area, the kind and
/// the name of the skill in front of its own path.
pub fn check_brain_path(path: &str) -> Result<(), PathProblem> {
    const IN_FRONT: usize = 3;
    if path.len() > (IN_FRONT + 1) * MAX_PATH_BYTES {
        return Err(PathProblem::TooLong);
    }
    if path.split('/').count() > IN_FRONT + MAX_PATH_LEVELS {
        return Err(PathProblem::TooDeep);
    }
    path.split('/').try_for_each(check_part)
}

fn check_part(part: &str) -> Result<(), PathProblem> {
    if part.is_empty() {
        return Err(PathProblem::Empty);
    }
    if part == "." || part == ".." {
        return Err(PathProblem::OtherFolder);
    }
    if part.contains(['\\', ':', '*', '?', '"', '<', '>', '|']) {
        return Err(PathProblem::BadCharacter);
    }
    // Some emoji and scripts can't be written without these, for example Persian words.
    let joins = |c: char| matches!(c, '\u{200c}' | '\u{200d}' | '\u{fe0e}' | '\u{fe0f}');
    let is_bad = |c: char| c.is_control() || (is_invisible(c) && !joins(c));
    if part.contains(is_bad) || (part.contains(joins) && guard::clean(part) != part) {
        return Err(PathProblem::Invisible);
    }
    if part.ends_with(|c: char| c == '.' || c.is_whitespace()) {
        return Err(PathProblem::BadEnding);
    }
    if is_reserved(part) {
        return Err(PathProblem::Reserved);
    }
    if is_git(&fold(part)) {
        return Err(PathProblem::Git);
    }
    Ok(())
}

/// Could these two names, or two whole paths, be the same file on a system that ignores upper
/// and lower case, such as Windows and most Macs? When in doubt, the answer is yes.
pub fn same_file_name(a: &str, b: &str) -> bool {
    a == b || file_key(a) == file_key(b)
}

/// The same for names or paths that could be the same file, see [`same_file_name`].
pub fn file_key(path: &str) -> String {
    path.split('/').map(fold).collect::<Vec<_>>().join("/")
}

/// The form in which names are compared. Going through capital letters also joins letters that
/// have several small forms, such as `ß` and `ss` or the two forms of the Greek sigma.
fn fold(part: &str) -> String {
    let small: String = part
        .trim_end_matches(['.', ' '])
        .chars()
        .filter(|c| !is_invisible(*c))
        .flat_map(char::to_lowercase)
        .collect();
    let folded: String = compose(&small)
        .chars()
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .collect();
    compose(&folded)
}

/// `.git`, or the short name that Windows gives to a `.git` folder, such as `GIT~1`.
fn is_git(folded: &str) -> bool {
    folded == ".git"
        || folded
            .strip_prefix("git~")
            .is_some_and(|number| number.starts_with(|c: char| c.is_ascii_digit()))
}

/// Names of devices on Windows. An ending does not help: `nul.txt` is still the device `nul`.
fn is_reserved(part: &str) -> bool {
    let name = part.split('.').next().unwrap_or(part).trim_end_matches(' ');
    let name = name.to_lowercase();
    let port = name.strip_prefix("com").or(name.strip_prefix("lpt"));
    ["con", "prn", "aux", "nul", "conin$", "conout$", "clock$"].contains(&name.as_str())
        || port.is_some_and(|number| {
            let mut chars = number.chars();
            matches!(chars.next(), Some('0'..='9' | '¹' | '²' | '³')) && chars.next().is_none()
        })
}

/// Characters that nobody can see: zero-width characters, direction changes, tags, blank
/// letters and code points that are no characters at all.
pub(crate) fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fdd0}'..='\u{fdef}'
        | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
        | '\u{1bca0}'..='\u{1bca3}' | '\u{1d159}' | '\u{1d173}'..='\u{1d17a}'
        | '\u{e0000}'..='\u{e0fff}')
        || u32::from(c) & 0xfffe == 0xfffe
}

/// Write every letter and its marks as the one character that stands for both, if there is one.
/// This is Unicode's normal form NFC for text that is already in lower case.
///
/// An `é` can also be stored as `e` and an accent. Nobody sees the difference, and a Mac takes
/// both for the same file name, but Windows and Linux do not.
pub(crate) fn compose(text: &str) -> String {
    if text.chars().all(|c| c < '\u{300}') {
        // There are no separate marks and no other forms below this point.
        return text.to_owned();
    }
    let unicode = &*UNICODE;
    let mut apart = Vec::new();
    for c in text.chars() {
        unicode.take_apart(c, &mut apart);
    }
    for marks in apart.chunk_by_mut(|a, b| unicode.class(*a) > 0 && unicode.class(*b) > 0) {
        marks.sort_by_key(|mark| unicode.class(*mark));
    }
    let mut out: Vec<char> = Vec::with_capacity(apart.len());
    let mut letter = None;
    for c in apart {
        let class = unicode.class(c);
        if let Some(at) = letter {
            // A mark that stays separate keeps later marks of its class from reaching the letter.
            let free = at + 1 == out.len() || out.last().is_some_and(|m| unicode.class(*m) < class);
            if free && let Some(joined) = unicode.join(out[at], c) {
                out[at] = joined;
                continue;
            }
        }
        if class == 0 {
            letter = Some(out.len());
        }
        out.push(c);
    }
    out.into_iter().collect()
}

/// What Unicode says about letters and marks. The tables below are complete for lower-case
/// characters up to Unicode 15, and later versions never change what is in them.
#[derive(Default)]
struct Unicode {
    joined: HashMap<(char, char), char>,
    apart: HashMap<char, (char, Option<char>)>,
    classes: HashMap<char, u8>,
}

static UNICODE: LazyLock<Unicode> = LazyLock::new(|| {
    let mut unicode = Unicode::default();
    for (table, join) in [(JOINED, true), (APART, false)] {
        for (mark, letters) in runs(table) {
            let mut letters = letters.chars();
            while let (Some(letter), Some(both)) = (letters.next(), letters.next()) {
                unicode.apart.insert(both, (letter, Some(mark)));
                if join {
                    unicode.joined.insert((letter, mark), both);
                }
            }
        }
    }
    for (first, others) in runs(SAME) {
        unicode
            .apart
            .extend((first..).zip(others.chars().map(|other| (other, None))));
    }
    let mut class = 0;
    for word in CLASSES.split_ascii_whitespace() {
        if let Some(number) = word.strip_suffix(':') {
            class = number.parse().unwrap_or(0);
        } else {
            let (first, last) = word.split_once('-').unwrap_or((word, word));
            if let (Some(first), Some(last)) = (from_hex(first), from_hex(last)) {
                unicode
                    .classes
                    .extend((first..=last).map(|mark| (mark, class)));
            }
        }
    }
    unicode
});

fn runs(table: &str) -> impl Iterator<Item = (char, &str)> {
    let mut words = table.split_ascii_whitespace();
    std::iter::from_fn(move || Some((from_hex(words.next()?)?, words.next()?)))
}

fn from_hex(number: &str) -> Option<char> {
    char::from_u32(u32::from_str_radix(number, 16).ok()?)
}

/// Korean syllables are calculated from their two or three parts, there is no table for them.
const SYLLABLES: std::ops::Range<u32> = 0xac00..0xd7a4;

impl Unicode {
    /// Marks of different classes don't touch each other. Zero means that it is no mark.
    fn class(&self, c: char) -> u8 {
        self.classes.get(&c).copied().unwrap_or(0)
    }

    fn take_apart(&self, c: char, out: &mut Vec<char>) {
        if SYLLABLES.contains(&u32::from(c)) {
            let number = u32::from(c) - SYLLABLES.start;
            out.extend(char::from_u32(0x1100 + number / 588));
            out.extend(char::from_u32(0x1161 + number % 588 / 28));
            if number % 28 > 0 {
                out.extend(char::from_u32(0x11a7 + number % 28));
            }
        } else if let Some((letter, mark)) = self.apart.get(&c) {
            self.take_apart(*letter, out);
            out.extend(mark);
        } else {
            out.push(c);
        }
    }

    fn join(&self, letter: char, mark: char) -> Option<char> {
        let (a, b) = (u32::from(letter), u32::from(mark));
        if (0x1100..0x1113).contains(&a) && (0x1161..0x1176).contains(&b) {
            char::from_u32(SYLLABLES.start + ((a - 0x1100) * 21 + b - 0x1161) * 28)
        } else if SYLLABLES.contains(&a)
            && (a - SYLLABLES.start) % 28 == 0
            && (0x11a8..0x11c3).contains(&b)
        {
            char::from_u32(a + b - 0x11a7)
        } else {
            self.joined.get(&(letter, mark)).copied()
        }
    }
}

// Made from the Unicode 15.0 character database. Marks, right-to-left letters and characters that
// an editor might replace are written as numbers. A test compares the whole content with a hash.

/// Marks, each with letters and what the letter and the mark make together.
const JOINED: &str = "
300 aàeèiìoòuùüǜnǹеѐиѝēḕōṑwẁâầăằêềôồơờưừyỳἀἂἁἃἐἒἑἓἠἢἡἣἰἲἱἳὀὂὁὃὐὒὑὓὠὢὡὣαὰεὲηὴιὶοὸυὺωὼ
300 \u{1fbf}\u{1fcd}ϊῒ\u{1ffe}\u{1fdd}ϋῢ\u{a8}\u{1fed}
301 aáeéiíoóuúyýcćlĺnńrŕsśzźüǘgǵåǻæǽøǿ\u{a8}\u{385}ϊΐαάεέηήιίϋΰοόυύωώϒϓгѓкќçḉēḗïḯkḱmḿõṍōṓpṕũṹwẃâấ
301 ăắêếôốơớưứἀἄἁἅἐἔἑἕἠἤἡἥἰἴἱἵὀὄὁὅὐὔὑὕὠὤὡὥ\u{1fbf}\u{1fce}\u{1ffe}\u{1fde}
302 aâeêiîoôuûcĉgĝhĥjĵsŝwŵyŷzẑạậẹệọộ
303 aãnñoõiĩuũvṽâẫăẵeẽêễôỗơỡưữyỹ
304 aāeēiīoōuūüǖäǟȧǡæǣǫǭöȫõȭȯȱyȳиӣуӯgḡḷḹṛṝαᾱιῑυῡ
306 aăeĕgğiĭoŏuŭийуўжӂаӑеӗȩḝạặαᾰιῐυῠ
307 cċeėgġzżaȧoȯbḃdḋfḟhḣmṁnṅpṗrṙsṡśṥšṧṣṩtṫwẇxẋyẏſẛ
308 aäeëiïoöuüyÿιϊυϋϒϔеёіїаӓәӛжӝзӟиӥоӧөӫэӭуӱчӵыӹhḧõṏūṻwẅxẍtẗ
309 aảâẩăẳeẻêểiỉoỏôổơởuủưửyỷ
30a aåuůwẘyẙ
30b oőuűуӳ
30c cčdďeělľnňrřsštťzžaǎiǐoǒuǔüǚgǧkǩʒǯjǰhȟ
30f aȁeȅiȉoȍrȑuȕѵѷ
311 aȃeȇiȋoȏrȓuȗ
313 αἀεἐηἠιἰοὀυὐωὠρῤ
314 αἁεἑηἡιἱοὁυὑωὡρῥ
31b oơuư
323 bḅdḍhḥkḳlḷmṃnṇrṛsṣtṭvṿwẉzẓaạeẹiịoọơợuụưựyỵ
324 uṳ
325 aḁ
326 sștț
327 cçgģkķlļnņrŗsştţeȩdḑhḩ
328 aąeęiįuųoǫ
32d dḓeḙlḽnṋtṱuṷ
32e hḫ
330 eḛiḭuṵ
331 bḇdḏkḵlḻnṉrṟtṯzẕhẖ
338 \u{2190}\u{219a}\u{2192}\u{219b}\u{2194}\u{21ae}\u{21d0}\u{21cd}\u{21d4}\u{21ce}
338 \u{21d2}\u{21cf}\u{2203}\u{2204}\u{2208}\u{2209}\u{220b}\u{220c}\u{2223}\u{2224}
338 \u{2225}\u{2226}\u{223c}\u{2241}\u{2243}\u{2244}\u{2245}\u{2247}\u{2248}\u{2249}\u{3d}\u{2260}
338 \u{2261}\u{2262}\u{224d}\u{226d}\u{3c}\u{226e}\u{3e}\u{226f}\u{2264}\u{2270}\u{2265}\u{2271}
338 \u{2272}\u{2274}\u{2273}\u{2275}\u{2276}\u{2278}\u{2277}\u{2279}\u{227a}\u{2280}
338 \u{227b}\u{2281}\u{2282}\u{2284}\u{2283}\u{2285}\u{2286}\u{2288}\u{2287}\u{2289}
338 \u{22a2}\u{22ac}\u{22a8}\u{22ad}\u{22a9}\u{22ae}\u{22ab}\u{22af}\u{227c}\u{22e0}
338 \u{227d}\u{22e1}\u{2291}\u{22e2}\u{2292}\u{22e3}\u{22b2}\u{22ea}\u{22b3}\u{22eb}
338 \u{22b4}\u{22ec}\u{22b5}\u{22ed}
342 ἀἆἁἇἠἦἡἧἰἶἱἷὐὖὑὗὠὦὡὧαᾶ\u{a8}\u{1fc1}ηῆ\u{1fbf}\u{1fcf}ιῖϊῗ\u{1ffe}\u{1fdf}υῦϋῧωῶ
345 ἀᾀἁᾁἂᾂἃᾃἄᾄἅᾅἆᾆἇᾇἠᾐἡᾑἢᾒἣᾓἤᾔἥᾕἦᾖἧᾗὠᾠὡᾡὢᾢὣᾣὤᾤὥᾥὦᾦὧᾧὰᾲαᾳάᾴᾶᾷὴῂηῃήῄῆῇὼῲωῳώῴῶῷ
653 \u{627}\u{622}
654 \u{627}\u{623}\u{648}\u{624}\u{64a}\u{626}\u{6d5}\u{6c0}\u{6c1}\u{6c2}\u{6d2}\u{6d3}
655 \u{627}\u{625}
93c नऩरऱळऴ
9be \u{9c7}\u{9cb}
9d7 \u{9c7}\u{9cc}
b3e \u{b47}\u{b4b}
b56 \u{b47}\u{b48}
b57 \u{b47}\u{b4c}
bbe \u{bc6}\u{bca}\u{bc7}\u{bcb}
bd7 ஒஔ\u{bc6}\u{bcc}
c56 \u{c46}\u{c48}
cc2 \u{cc6}\u{cca}
cd5 \u{cbf}\u{cc0}\u{cc6}\u{cc7}\u{cca}\u{ccb}
cd6 \u{cc6}\u{cc8}
d3e \u{d46}\u{d4a}\u{d47}\u{d4b}
d57 \u{d46}\u{d4c}
dca \u{dd9}\u{dda}\u{ddc}\u{ddd}
dcf \u{dd9}\u{ddc}
ddf \u{dd9}\u{dde}
102e ဥဦ
1b35 ᬅᬆᬇᬈᬉᬊᬋᬌᬍᬎᬑᬒ\u{1b3a}\u{1b3b}\u{1b3c}\u{1b3d}\u{1b3e}\u{1b40}\u{1b3f}\u{1b41}\u{1b42}\u{1b43}
3099 かがきぎくぐけげこごさざしじすずせぜそぞただちぢつづてでとどはばひびふぶへべほぼうゔゝゞカガ
3099 キギクグケゲコゴサザシジスズセゼソゾタダチヂツヅテデトドハバヒビフブヘベホボウヴワヷヰヸヱヹ
3099 ヲヺヽヾ
309a はぱひぴふぷへぺほぽハパヒピフプヘペホポ
110ba 𑂙𑂚𑂛𑂜𑂥𑂫
11127 \u{11131}\u{1112e}\u{11132}\u{1112f}
1133e \u{11347}\u{1134b}
11357 \u{11347}\u{1134c}
114b0 \u{114b9}\u{114bc}
114ba \u{114b9}\u{114bb}
114bd \u{114b9}\u{114be}
115af \u{115b8}\u{115ba}\u{115b9}\u{115bb}
11930 \u{11935}\u{11938}
";
/// The same for characters that Unicode always writes as letter and mark.
const APART: &str = "
301 \u{308}\u{344}
338 \u{2add}\u{2adc}
5b4 \u{5d9}\u{fb1d}
5b7 \u{5f2}\u{fb1f}\u{5d0}\u{fb2e}
5b8 \u{5d0}\u{fb2f}
5b9 \u{5d5}\u{fb4b}
5bc \u{5d0}\u{fb30}\u{5d1}\u{fb31}\u{5d2}\u{fb32}\u{5d3}\u{fb33}\u{5d4}\u{fb34}\u{5d5}\u{fb35}
5bc \u{5d6}\u{fb36}\u{5d8}\u{fb38}\u{5d9}\u{fb39}\u{5da}\u{fb3a}\u{5db}\u{fb3b}\u{5dc}\u{fb3c}
5bc \u{5de}\u{fb3e}\u{5e0}\u{fb40}\u{5e1}\u{fb41}\u{5e3}\u{fb43}\u{5e4}\u{fb44}\u{5e6}\u{fb46}
5bc \u{5e7}\u{fb47}\u{5e8}\u{fb48}\u{5e9}\u{fb49}\u{5ea}\u{fb4a}
5bf \u{5d1}\u{fb4c}\u{5db}\u{fb4d}\u{5e4}\u{fb4e}
5c1 \u{5e9}\u{fb2a}\u{fb49}\u{fb2c}
5c2 \u{5e9}\u{fb2b}\u{fb49}\u{fb2d}
93c क\u{958}ख\u{959}ग\u{95a}ज\u{95b}ड\u{95c}ढ\u{95d}फ\u{95e}य\u{95f}
9bc ড\u{9dc}ঢ\u{9dd}য\u{9df}
a3c ਲ\u{a33}ਸ\u{a36}ਖ\u{a59}ਗ\u{a5a}ਜ\u{a5b}ਫ\u{a5e}
b3c ଡ\u{b5c}ଢ\u{b5d}
f72 \u{f71}\u{f73}
f74 \u{f71}\u{f75}
f80 \u{fb2}\u{f76}\u{fb3}\u{f78}\u{f71}\u{f81}
fb5 ཀ\u{f69}\u{f90}\u{fb9}
fb7 ག\u{f43}ཌ\u{f4d}ད\u{f52}བ\u{f57}ཛ\u{f5c}\u{f92}\u{f93}\u{f9c}\u{f9d}\u{fa1}\u{fa2}
fb7 \u{fa6}\u{fa7}\u{fab}\u{fac}
1d165 \u{1d157}\u{1d15e}\u{1d158}\u{1d15f}\u{1d1b9}\u{1d1bb}\u{1d1ba}\u{1d1bc}
1d16e \u{1d15f}\u{1d160}\u{1d1bb}\u{1d1bd}\u{1d1bc}\u{1d1be}
1d16f \u{1d15f}\u{1d161}\u{1d1bb}\u{1d1bf}\u{1d1bc}\u{1d1c0}
1d170 \u{1d15f}\u{1d162}
1d171 \u{1d15f}\u{1d163}
1d172 \u{1d15f}\u{1d164}
";
/// Runs of characters that are only another way to write the ones listed here.
const SAME: &str = "
340 \u{300}\u{301}  343 \u{313}  374 \u{2b9}  37e \u{3b}  387 \u{b7}  1f71 ά  1f73 έ  1f75 ή
1f77 ί  1f79 ό  1f7b ύ  1f7d ώ  1fbe ι  1fd3 ΐ  1fe3 ΰ  1fee \u{385}\u{60}  1ffd \u{b4}
2000 \u{2002}\u{2003}  2329 \u{3008}\u{3009}
f900 豈更車賈滑串句龜龜契金喇奈懶癩羅蘿螺裸邏樂洛烙珞落酪駱亂卵欄爛蘭鸞嵐濫藍襤拉臘蠟廊朗浪狼郎來
f92e 冷勞擄櫓爐盧老蘆虜路露魯鷺碌祿綠菉錄鹿論壟弄籠聾牢磊賂雷壘屢樓淚漏累縷陋勒肋凜凌稜綾菱陵讀拏
f95c 樂諾丹寧怒率異北磻便復不泌數索參塞省葉說殺辰沈拾若掠略亮兩凉梁糧良諒量勵呂女廬旅濾礪閭驪麗黎
f98a 力曆歷轢年憐戀撚漣煉璉秊練聯輦蓮連鍊列劣咽烈裂說廉念捻殮簾獵令囹寧嶺怜玲瑩羚聆鈴零靈領例禮醴
f9b8 隸惡了僚寮尿料樂燎療蓼遼龍暈阮劉杻柳流溜琉留硫紐類六戮陸倫崙淪輪律慄栗率隆利吏履易李梨泥理痢
f9e6 罹裏裡里離匿溺吝燐璘藺隣鱗麟林淋臨立笠粒狀炙識什茶刺切度拓糖宅洞暴輻行降見廓兀嗀
fa10 塚  fa12 晴
fa15 凞猪益礼神祥福靖精羽
fa20 蘒  fa22 諸  fa25 逸都
fa2a 飯飼館鶴郞隷侮僧免勉勤卑喝嘆器塀墨層屮悔慨憎懲敏既暑梅海渚漢煮爫琢碑社祉祈祐祖祝禍禎穀突節練
fa58 縉繁署者臭艹艹著褐視謁謹賓贈辶逸難響頻恵𤋮舘
fa70 並况全侀充冀勇勺喝啕喙嗢塚墳奄奔婢嬨廒廙彩徭惘慎愈憎慠懲戴揄搜摒敖晴朗望杖歹殺流滛滋漢瀞煮瞧
fa9e 爵犯猪瑱甆画瘝瘟益盛直睊着磌窱節类絛練缾者荒華蝹襁覆視調諸請謁諾諭謹變贈輸遲醙鉶陼難靖韛響頋
facc 頻鬒龜𢡊𢡄𣏕㮝䀘䀹𥉉𥳐𧻓齃龎
2f800 丽丸乁𠄢你侮侻倂偺備僧像㒞𠘺免兔兤具𠔜㒹內再𠕋冗冤仌冬况𩇟凵刃㓟刻剆割剷㔕勇勉勤勺包匆北卉卑
2f82e 博即卽卿卿卿𠨬灰及叟𠭣叫叱吆咞吸呈周咢哶唐啓啣善善喙喫喳嗂圖嘆圗噑噴切壮城埴堍型堲報墬𡓤売壷
2f85c 夆多夢奢𡚨𡛪姬娛娧姘婦㛮㛼嬈嬾嬾𡧈寃寘寧寳𡬘寿将当尢㞁屠屮峀岍𡷤嵃𡷦嵮嵫嵼巡巢㠯巽帨帽幩㡢𢆃
2f88a 㡼庰庳庶廊𪎒廾𢌱𢌱舁弢弢㣇𣊸𦇚形彫㣣徚忍志忹悁㤺㤜悔𢛔惇慈慌慎慌慺憎憲憤憯懞懲懶成戛扝抱拔捐
2f8b8 𢬌挽拼捨掃揤𢯱搢揅掩㨮摩摾撝摷㩬敏敬𣀊旣書晉㬙暑㬈㫤冒冕最暜肭䏙朗望朡杞杓𣏃㭉柺枅桒梅𣑭梎栟
2f8e6 椔㮝楂榣槪檨𣚣櫛㰘次𣢧歔㱎歲殟殺殻𣪍𡴋𣫺汎𣲼沿泍汧洖派海流浩浸涅𣴞洴港湮㴳滋滇𣻑淹潮𣽞𣾎濆瀹
2f914 瀞瀛㶖灊災灷炭𠔥煅𤉣熜𤎫爨爵牐𤘈犀犕𤜵𤠔獺王㺬玥㺸㺸瑇瑜瑱璅瓊㼛甤𤰶甾𤲒異𢆟瘐𤾡𤾸𥁄㿼䀈直𥃳
2f942 𥃲𥄙𥄳眞真真睊䀹瞋䁆䂖𥐝硎碌磌䃣𥘦祖𥚚𥛅福秫䄯穀穊穏𥥼𥪧𥪧竮䈂𥮫篆築䈧𥲀糒䊠糨糣紀𥾆絣䌁緇縂
2f970 繅䌴𦈨𦉇䍙𦋙罺𦌾羕翺者𦓚𦔣聠𦖨聰𣍟䏕育脃䐋脾媵𦞧𦞵𣎓𣎜舁舄辞䑫芑芋芝劳花芳芽苦𦬼若茝荣莭茣莽
2f99e 菧著荓菊菌菜𦰶𦵫𦳕䔫蓱蓳蔖𧏊蕤𦼬䕝䕡𦾱𧃒䕫虐虜虧虩蚩蚈蜎蛢蝹蜨蝫螆䗗蟡蠁䗹衠衣𧙧裗裞䘵裺㒻𧢮
2f9cc 𧥦䚾䛇誠諭變豕𧲨貫賁贛起𧼯𠠄跋趼跰𠣞軔輸𨗒𨗭邔郱鄑𨜮鄛鈸鋗鋘鉼鏹鐕𨯺開䦕閷𨵷䧦雃嶲霣𩅅𩈚䩮䩶
2f9fa 韠𩐊䪲𩒖頋頋頩𩖶飢䬳餩馧駂駾䯎𩬰鬒鱀鳽䳎䳭鵧𪃎䳸𪄅𪈎𪊑麻䵖黹黾鼅鼏鼖鼻𪘀
";
/// Marks by class. Marks of different classes may be typed in any order.
const CLASSES: &str = "
1: 334-338 1cd4 1ce2-1ce8 20d2-20d3 20d8-20da 20e5-20e6 20ea-20eb 10a39 16af0-16af4 1bc9e
1d167-1d169 6: 16ff0-16ff1 7: 93c 9bc a3c abc b3c c3c cbc 1037 1b34 1be6 1c37 a9b3 110ba 11173
111ca 11236 112e9 1133b-1133c 11446 114c3 115c0 116b7 1183a 11943 11d42 1e94a 8: 3099-309a 9: 94d
9cd a4d acd b4d bcd c4d ccd d3b-d3c d4d dca e3a eba f84 1039-103a 1714-1715 1734 17d2 1a60 1b44
1baa-1bab 1bf2-1bf3 2d7f a806 a82c a8c4 a953 a9c0 aaf6 abed 10a3f 11046 11070 1107f 110b9
11133-11134 111c0 11235 112ea 1134d 11442 114c2 115bf 1163f 116b6 1172b 11839 1193d-1193e 119e0
11a34 11a47 11a99 11c3f 11d44-11d45 11d97 11f41-11f42 10: 5b0 11: 5b1 12: 5b2 13: 5b3 14: 5b4 15:
5b5 16: 5b6 17: 5b7 18: 5b8 5c7 19: 5b9-5ba 20: 5bb 21: 5bc 22: 5bd 23: 5bf 24: 5c1 25: 5c2 26:
fb1e 27: 64b 8f0 28: 64c 8f1 29: 64d 8f2 30: 618 64e 31: 619 64f 32: 61a 650 33: 651 34: 652 35:
670 36: 711 84: c55 91: c56 103: e38-e39 107: e48-e4b 118: eb8-eb9 122: ec8-ecb 129: f71 130: f72
f7a-f7d f80 132: f74 202: 321-322 327-328 1dd0 214: 1dce 216: 31b f39 1d165-1d166 1d16e-1d172 218:
1dfa 302a 220: 316-319 31c-320 323-326 329-333 339-33c 347-349 34d-34e 353-356 359-35a 591 596 59b
5a2-5a7 5aa 5c5 655-656 65c 65f 6e3 6ea 6ed 731 734 737-739 73b-73c 73e 742 744 746 748 7f2 7fd
859-85b 899-89b 8cf-8d3 8e3 8e6 8e9 8ed-8ef 8f6 8f9-8fa 952 f18-f19 f35 f37 fc6 108d 193b 1a18
1a7f 1ab5-1aba 1abd 1abf-1ac0 1ac3-1ac4 1aca 1b6c 1cd5-1cd9 1cdc-1cdf 1ced 1dc2 1dca 1dcf 1df9
1dfd 1dff 20e8 20ec-20ef a92b-a92d aab4 fe27-fe2d 101fd 102e0 10a0d 10a3a 10ae6 10efd-10eff
10f46-10f47 10f4b 10f4d-10f50 10f83 10f85 1d17b-1d182 1d18a-1d18b 1e4ee 1e8d0-1e8d6 222: 59a 5ad
1939 302d 224: 302e-302f 226: 1d16d 228: 5ae 18a9 1df7-1df8 302b 230: 300-314 33d-344 346 34a-34c
350-352 357 35b 363-36f 483-487 592-595 597-599 59c-5a1 5a8-5a9 5ab-5ac 5af 5c4 610-617 653-654
657-65b 65d-65e 6d6-6dc 6df-6e2 6e4 6e7-6e8 6eb-6ec 730 732-733 735-736 73a 73d 73f-741 743 745
747 749-74a 7eb-7f1 7f3 816-819 81b-823 825-827 829-82d 898 89c-89f 8ca-8ce 8d4-8e1 8e4-8e5
8e7-8e8 8ea-8ec 8f3-8f5 8f7-8f8 8fb-8ff 951 953-954 9fe f82-f83 f86-f87 135d-135f 17dd 193a 1a17
1a75-1a7c 1ab0-1ab4 1abb-1abc 1ac1-1ac2 1ac5-1ac9 1acb-1ace 1b6b 1b6d-1b73 1cd0-1cd2 1cda-1cdb
1ce0 1cf4 1cf8-1cf9 1dc0-1dc1 1dc3-1dc9 1dcb-1dcc 1dd1-1df5 1dfb 1dfe 20d0-20d1 20d4-20d7
20db-20dc 20e1 20e7 20e9 20f0 2cef-2cf1 2de0-2dff a66f a674-a67d a69e-a69f a6f0-a6f1 a8e0-a8f1
aab0 aab2-aab3 aab7-aab8 aabe-aabf aac1 fe20-fe26 fe2e-fe2f 10376-1037a 10a0f 10a38 10ae5
10d24-10d27 10eab-10eac 10f48-10f4a 10f4c 10f82 10f84 11100-11102 11366-1136c 11370-11374 1145e
16b30-16b36 1d185-1d189 1d1aa-1d1ad 1d242-1d244 1e000-1e006 1e008-1e018 1e01b-1e021 1e023-1e024
1e026-1e02a 1e08f 1e130-1e136 1e2ae 1e2ec-1e2ef 1e4ef 1e944-1e949 232: 315 31a 358 1df6 302c
1e4ec-1e4ed 233: 35c 35f 362 1dfc 234: 35d-35e 360-361 1dcd 240: 345
";

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use sha1::{Digest, Sha1};

    use super::*;

    /// The number of characters that `change` changes, and a hash of all of them.
    fn fingerprint(change: impl Fn(char) -> Option<Vec<u8>>) -> (usize, String) {
        let mut hash = Sha1::new();
        let mut count = 0;
        for c in '\0'..=char::MAX {
            if let Some(result) = change(c) {
                hash.update(c.to_string());
                hash.update(result);
                count += 1;
            }
        }
        let hash = hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        (count, hash)
    }

    /// The expected numbers come from the `unicodedata` module of Python 3.12 (Unicode 15.0).
    #[test]
    fn unicode_tables_are_complete() {
        let small = |c: char| c.to_lowercase().eq([c]);
        let composed = fingerprint(|c| {
            let new = compose(&c.to_string());
            (small(c) && new != c.to_string()).then(|| new.into_bytes())
        });
        let apart = fingerprint(|c| {
            let mut new = Vec::new();
            UNICODE.take_apart(c, &mut new);
            (small(c) && new != [c]).then(|| new.iter().collect::<String>().into_bytes())
        });
        let classes = fingerprint(|c| (UNICODE.class(c) > 0).then(|| vec![UNICODE.class(c)]));
        for ((count, hash), expected) in [
            (composed, (1110, "96c6e86e96898797f840eb6f9acf2d49bac38885")),
            (apart, (12853, "7d7840778c6db442b540241c9ac91b5c344a9a6f")),
            (classes, (922, "66b704714acc85af93845f1c1ec385fe30ff0d54")),
        ] {
            assert_eq!((count, hash.as_str()), expected);
        }
    }

    #[test]
    fn letters_and_marks_become_one_character() {
        for (apart, joined) in [
            ("e\u{301}te\u{301}", "\u{e9}t\u{e9}"),
            // Vietnamese keyboards type the two marks in either order.
            ("\u{ea}\u{323}", "\u{1ec7}"),
            ("\u{1eb9}\u{302}", "\u{1ec7}"),
            ("e\u{302}\u{323}", "\u{1ec7}"),
            ("\u{304b}\u{3099}", "\u{304c}"),
            ("\u{1112}\u{1161}\u{11ab}", "\u{d55c}"),
            ("\u{d558}\u{11ab}", "\u{d55c}"),
            ("\u{fa19}", "\u{795e}"),
            // Hindi: Unicode wants this letter as two characters.
            ("\u{95c}", "\u{921}\u{93c}"),
            // The first accent stays separate, so the second one can't pass it.
            ("b\u{301}\u{307}", "b\u{301}\u{307}"),
            ("\u{ac01}\u{11a8}", "\u{ac01}\u{11a8}"),
            ("\u{301}e", "\u{301}e"),
        ] {
            assert_eq!(compose(apart), joined, "{apart:?}");
            assert_eq!(compose(joined), joined, "{joined:?}");
        }
        assert_eq!(slug("E\u{301}te\u{301} 2025"), slug("Été 2025"));
        assert!(same_file_name("RE\u{301}SUME\u{301}.md", "résumé.md"));
        assert!(same_file_name("α\u{345}\u{301}", "ΆΙ"));
    }

    #[test]
    fn slugs_in_many_languages() {
        for (title, expected) in [
            ("Hello, World!", "hello-world"),
            ("  --Build & test: 2nd try--  ", "build-test-2nd-try"),
            ("Über Größe", "über-größe"),
            ("Préférences d'été", "préférences-d-été"),
            ("ΟΔΟΣ ΑΘΗΝΩΝ", "οδος-αθηνων"),
            ("Привет, МИР", "привет-мир"),
            ("إعدادات المشروع", "إعدادات-المشروع"),
            ("הגדרות הפרויקט", "הגדרות-הפרויקט"),
            ("क्या है यह?", "क्या-है-यह"),
            ("น้ำดื่ม ที่ชอบ", "น้ำดื่ม-ที่ชอบ"),
            ("プロジェクトの設定", "プロジェクトの設定"),
            ("我的项目（第二版）", "我的项目-第二版"),
            ("한국어 설정", "한국어-설정"),
            ("٣ أيام", "٣-أيام"),
            ("party 🎉🎉 plan", "party-plan"),
        ] {
            assert_eq!(slug(title), expected, "{title}");
        }
    }

    #[test]
    fn slug_is_never_empty_or_reserved() {
        for empty in [
            "",
            " ",
            "...",
            "🎉",
            "---",
            "\u{202e}",
            "\u{3164}\u{301}",
            "\0",
        ] {
            assert_eq!(slug(empty), "untitled", "{empty:?}");
        }
        for (title, expected) in [
            ("CON", "con-1"),
            ("nul", "nul-1"),
            ("Com1", "com1-1"),
            ("LPT9", "lpt9-1"),
            ("com¹", "com¹-1"),
            ("con.", "con-1"),
            ("Console", "console"),
            ("com10", "com10"),
        ] {
            assert_eq!(slug(title), expected, "{title}");
        }
    }

    #[test]
    fn slug_drops_what_nobody_can_see() {
        assert_eq!(
            slug("pass\u{200b}word\u{202e} list\u{e0041}"),
            "password-list"
        );
        assert_eq!(slug("\u{feff}notes"), "notes");
        assert_eq!(slug("a\0b\nc"), "a-b-c");
        assert_eq!(slug("../../etc/passwd"), "etc-passwd");
        assert_eq!(slug("C:\\Windows"), "c-windows");
    }

    #[test]
    fn long_titles_are_cut_after_a_word() {
        let name =
            slug("The quick brown fox jumps over the lazy dog and runs into the deep forest");
        assert_eq!(
            name,
            "the-quick-brown-fox-jumps-over-the-lazy-dog-and-runs-into"
        );
        // Exactly full: nothing is lost.
        let full = format!("{} {}", "a".repeat(30), "b".repeat(29));
        assert_eq!(slug(&full), full.replace(' ', "-"));
        // The word ends exactly where the room ends.
        assert_eq!(slug(&format!("{full} c")), full.replace(' ', "-"));
        // One long word.
        assert_eq!(slug(&"x".repeat(5000)), "x".repeat(60));
        assert_eq!(
            slug(&format!("a {}", "x".repeat(100))),
            format!("a-{}", "x".repeat(58))
        );
        // Chinese needs three bytes per letter.
        assert_eq!(slug(&"长".repeat(100)), "长".repeat(40));
        // A letter keeps its marks: this one needs six bytes with its vowel sign.
        assert_eq!(slug(&"कि".repeat(50)), "कि".repeat(20));
        let odd = format!("a{}", "कि".repeat(50));
        assert_eq!(slug(&odd), format!("a{}", "कि".repeat(19)));
        // A letter with thousands of marks.
        let zalgo = format!("a{}", "\u{316}".repeat(3000));
        assert!(slug(&zalgo).len() <= 120 && slug(&zalgo).starts_with('a'));
    }

    #[test]
    fn good_paths() {
        for path in [
            "a",
            "personal/facts/hello-world.md",
            "personal/skills/pdf tools/SKILL.md",
            "日本語/メモ　帳.md",
            "مشروع/ملاحظات.md",
            "party 🎉.md",
            ".gitignore",
            ".github/workflows/ci.yml",
            "git/readme",
            "git~x",
            "a/b/c/d/e/f/g/h",
            "console.txt",
            "com10",
            "COM",
            "null",
            "a..b",
            "...a",
            "-rf",
            "50% & more; $5 'x' `y`",
            // An airplane as a coloured picture, a cook, and "I go" in Persian.
            "\u{2708}\u{fe0f} Trips.md",
            "\u{1f469}\u{200d}\u{1f373}/cake.md",
            "\u{645}\u{6cc}\u{200c}\u{631}\u{648}\u{645}.md",
        ] {
            assert_eq!(check_rel_path(path), Ok(()), "{path}");
        }
        assert_eq!(check_rel_path(&"a".repeat(200)), Ok(()));
    }

    #[test]
    fn bad_paths() {
        use PathProblem::*;
        for (path, problem) in [
            ("", Empty),
            ("/", Empty),
            ("/etc/passwd", Empty),
            ("//server/share", Empty),
            ("a//b", Empty),
            ("a/", Empty),
            (".", OtherFolder),
            ("..", OtherFolder),
            ("../a", OtherFolder),
            ("a/../b", OtherFolder),
            ("a/./b", OtherFolder),
            ("a\\b", BadCharacter),
            ("..\\a", BadCharacter),
            ("C:/a", BadCharacter),
            ("C:a", BadCharacter),
            ("a.txt:stream", BadCharacter),
            ("a?", BadCharacter),
            ("a*b", BadCharacter),
            ("<a>", BadCharacter),
            ("a|b", BadCharacter),
            ("\"a\"", BadCharacter),
            ("a\0b", Invisible),
            ("a\nb", Invisible),
            ("a\tb", Invisible),
            ("a\u{7f}", Invisible),
            ("a\u{85}b", Invisible),
            ("a\u{200b}b", Invisible),
            ("a\u{200d}b", Invisible),
            ("a\u{200c}b", Invisible),
            ("a\u{fe0f}b", Invisible),
            (".g\u{200c}it", Invisible),
            ("a\u{202e}txt.exe", Invisible),
            ("a\u{2066}b", Invisible),
            ("\u{feff}a", Invisible),
            ("a\u{ad}b", Invisible),
            ("a\u{3164}", Invisible),
            ("a\u{e0061}", Invisible),
            ("a\u{ffff}", Invisible),
            ("a.", BadEnding),
            ("...", BadEnding),
            ("a ", BadEnding),
            ("a /b", BadEnding),
            ("a\u{a0}", BadEnding),
            ("a\u{3000}", BadEnding),
            ("con", Reserved),
            ("CON", Reserved),
            ("a/nul.txt", Reserved),
            ("Nul.tar.gz", Reserved),
            ("aux .c", Reserved),
            ("com1", Reserved),
            ("COM¹.md", Reserved),
            ("lpt0", Reserved),
            ("CONIN$", Reserved),
            (".git", Git),
            (".GIT/config", Git),
            ("a/.Git/hooks/pre-commit", Git),
            ("GIT~1", Git),
            ("git~2/config", Git),
            (".g\u{131}t", Git),
        ] {
            assert_eq!(check_rel_path(path), Err(problem), "{path:?}");
        }
        assert_eq!(check_rel_path(&"a".repeat(201)), Err(TooLong));
        assert_eq!(check_rel_path("a/b/c/d/e/f/g/h/i"), Err(TooDeep));
        assert_eq!(check_brain_path("p/skills/s/a/b/c/d/e/f/g/h"), Ok(()));
        assert_eq!(
            check_brain_path("p/skills/s/a/b/c/d/e/f/g/h/i"),
            Err(TooDeep)
        );
        let long = format!("p/skills/{0}/{0}", "x".repeat(MAX_PATH_BYTES));
        assert_eq!(check_brain_path(&long), Ok(()));
        assert_eq!(check_brain_path(&long.repeat(3)), Err(TooLong));
        assert_eq!(check_brain_path("p/../s"), Err(OtherFolder));
        assert_eq!(check_rel_path(&"/".repeat(150)), Err(TooDeep));
    }

    #[test]
    fn same_names() {
        for (a, b) in [
            ("a", "a"),
            ("Readme.MD", "README.md"),
            ("STRASSE", "straße"),
            ("STRAẞE", "straße"),
            ("ΟΔΟΣ", "οδος"),
            ("οδοσ", "οδος"),
            ("ПРИВЕТ", "привет"),
            ("\u{212a}elvin", "kelvin"),
            ("note", "note."),
            ("note", "no\u{200d}te"),
            ("A/b.md", "a/B.md"),
        ] {
            assert!(same_file_name(a, b) && same_file_name(b, a), "{a} {b}");
        }
        for (a, b) in [
            ("a", "b"),
            ("a", ""),
            ("résumé", "resume"),
            ("a/b", "ab"),
            ("a", "a/a"),
        ] {
            assert!(!same_file_name(a, b) && !same_file_name(b, a), "{a} {b}");
        }
    }

    proptest! {
        #[test]
        fn any_title_gives_a_good_name(title in "\\PC{0,80}|[\\x00-\\x7f]{0,200}|.{0,300}") {
            let name = slug(&title);
            prop_assert!(!name.is_empty());
            prop_assert!(name.chars().count() <= 60 && name.len() <= 120, "{name:?}");
            prop_assert_eq!(check_rel_path(&name), Ok(()));
            prop_assert_eq!(check_rel_path(&format!("{name}.md")), Ok(()));
            prop_assert!(!name.starts_with('-') && !name.ends_with('-') && !name.contains("--"));
            prop_assert_eq!(&slug(&name), &name);
        }

        #[test]
        fn accepted_paths_stay_inside_their_folder(path in "[a-zA-Z.~ :/\\\\\u{200d}-]{0,40}") {
            if check_rel_path(&path).is_ok() {
                let parts: Vec<_> = std::path::Path::new(&path).components().collect();
                prop_assert_eq!(parts.len(), path.split('/').count());
                for part in parts {
                    prop_assert!(matches!(part, std::path::Component::Normal(_)));
                }
            }
        }
    }
}
