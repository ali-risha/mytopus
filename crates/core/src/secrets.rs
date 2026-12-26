//! Finds passwords, keys and tokens in text, so that they are never stored.
//!
//! There are three signs to go by: the fixed form that many services give their tokens, a name
//! in front of the value such as `password =`, and values that can be checked, such as payment
//! cards and recovery phrases. No filter of this kind is complete. A password without any hint
//! around it looks like every other word.
//!
//! An invisible character in the middle of a secret would hide it from these rules, so text has
//! to go through [`crate::guard::clean`] first.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::ops::Range;
use std::sync::LazyLock;

use regex::{Regex, RegexBuilder};

/// One secret in a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Short plain name, such as `GitHub token`.
    pub kind: &'static str,
    /// First byte of the secret itself. A name in front of it is not included.
    pub start: usize,
    /// First byte after it.
    pub end: usize,
}

/// All secrets in the text, in order and without overlaps.
pub fn find(text: &str) -> Vec<Hit> {
    let mut found = Vec::new();
    private_keys(text, &mut found);
    formats(text, &mut found);
    addresses(text, &mut found);
    cards(text, &mut found);
    recovery_phrases(text, &mut found);
    // Everything up to here says exactly what it is. A name in front of a value does not.
    let exact = found.len();
    named_values(text, &mut found);

    let mut found: Vec<(Hit, bool)> = found
        .into_iter()
        .enumerate()
        .map(|(number, hit)| (hit, number < exact))
        .collect();
    found.sort_by_key(|(hit, _)| (hit.start, Reverse(hit.end)));
    let mut merged: Vec<(Hit, bool)> = Vec::new();
    for (hit, exact) in found {
        match merged.last_mut() {
            Some((last, last_exact)) if hit.start < last.end => {
                last.end = last.end.max(hit.end);
                if exact && !*last_exact {
                    last.kind = hit.kind;
                    *last_exact = true;
                }
            }
            _ => merged.push((hit, exact)),
        }
    }
    merged.into_iter().map(|(hit, _)| hit).collect()
}

/// The text with `[removed: <kind>]` in place of every secret, and the kinds in the order in
/// which they were removed.
pub fn redact(text: &str) -> (String, Vec<&'static str>) {
    let mut done = 0;
    let mut clean = String::with_capacity(text.len());
    let mut kinds = Vec::new();
    for hit in find(text) {
        clean.push_str(&text[done..hit.start]);
        clean.push_str("[removed: ");
        clean.push_str(hit.kind);
        clean.push(']');
        kinds.push(hit.kind);
        done = hit.end;
    }
    clean.push_str(&text[done..]);
    (clean, kinds)
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern that the tests use")
}

// ---------------------------------------------------------------------------------------------
// Tokens with a fixed form

/// Does the beginning of a token leave no doubt, or must the rest look random as well?
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sign {
    Sure,
    Weak,
}
use Sign::{Sure, Weak};

/// Forms of tokens, from the documentation of the services and from public rule sets of secret
/// scanners. If only a part is secret, it is in a group. `\w` means ASCII letters, digits and
/// `_` here. When two rows find the same token, the upper one names it.
#[rustfmt::skip]
const FORMATS: &[(&str, Sign, &str)] = &[
    // Code and packages
    ("GitHub token", Sure, r"gh[oprsu]_\w{20,}(?:[.-][\w-]{10,})*|github_pat_\w{30,}"),
    ("GitLab token", Sure, r"gl(?:agent|cbt|dt|ffct|ft|imt|oas|pat|ptt|rt|rtr|soat|wt)-[\w.-]{20,}"),
    ("GitLab token", Sure, r"GR1348941[\w-]{20,}"),
    ("Atlassian token", Sure, r"AT(?:ATT|CTT|STT)3[\w=.-]{40,}|ATBB\w{24,}"),
    ("npm token", Sure, r"npm_[A-Za-z0-9]{30,}"),
    ("PyPI token", Sure, r"pypi-[\w-]{50,}"),
    ("RubyGems key", Sure, r"rubygems_[0-9a-f]{40,}"),
    ("crates.io token", Weak, r"cio[A-Za-z0-9]{32}\b"),
    ("NuGet key", Weak, r"oy2[a-z0-9]{43}\b"),
    ("Docker token", Sure, r"dckr_(?:pat|oat)_[\w-]{20,}"),
    ("JFrog token", Weak, r"AKCp[A-Za-z0-9]{60,}|cmVmdGtu[A-Za-z0-9]{50,}"),
    ("Postman key", Sure, r"PMAK-[0-9a-f]{24}-[0-9a-f]{34}"),
    ("CircleCI token", Sure, r"CCIP(?:AT|RJ)_\w{20,}"),
    ("SonarQube token", Sure, r"sq[apu]_[0-9a-f]{40}\b"),
    // Cloud
    ("AWS key", Sure, r#"A(?:KIA|SIA|BIA|CCA|3T[A-Z0-9])[A-Z0-9]{16}\b(?:["']?[\s,;:|]{1,5}["']?[\w/+]{40}\b)?"#),
    ("AWS key", Sure, r"ABSK[\w+/]{80,}={0,2}|bedrock-api-key-[\w+/=-]{40,}|amzn\.mws\.[0-9a-f-]{36}"),
    ("AWS key", Sure, r"(?:FwoGZXIvYXdz|IQoJb3JpZ2lu)[\w+/=-]{60,}"),
    ("Google key", Sure, r"AIza[\w-]{35,}|AQ\.A[\w-]{40,}|GOCSPX-[\w-]{20,}|ya29\.[\w.-]{20,}|1//0[\w-]{30,}"),
    ("Google key", Weak, r"AAAA[\w-]{7}:[\w-]{100,}"),
    ("Azure key", Sure, r"(?i:AccountKey|SharedAccessKey|AccessKey)=([\w+/]{40,}={0,2})"),
    ("Azure key", Weak, r"[\w.~-]{0,3}\dQ~[\w.~-]{31,}"),
    ("Azure key", Weak, r"\w{52}JQQJ9[9DH]\w{20,}"),
    ("Azure key", Weak, r"\w{76}AZDO\w{4}\b"),
    ("Azure key", Weak, r"[\w+/]{76}(?:\+ASt|ACDb|\+ABa|\+AMC)[\w+/]{6}=="),
    ("Azure key", Weak, r"[\w-]{44}AzFu[\w-]{6}=="),
    ("Azure key", Weak, r"[\w+/]{33}(?:AIoT|\+ASb|\+AEh|\+ARm)[\w+/]{6}="),
    ("Azure key", Weak, r"\w{42}AzSe[A-D]\w{5}\b"),
    ("Azure key", Weak, r"[\w+/]{42}\+ACR[A-D]\w{5}\b"),
    ("signed web address", Sure, r"(?:X-(?:Amz|Goog)-Signature|sig)=([\w%+/-]{40,}=*)"),
    ("DigitalOcean token", Sure, r"do[oprt]_v1_[0-9a-f]{40,}"),
    ("Cloudflare token", Sure, r"cf(?:k|ut|at)_[\w-]{40,}|v1\.0-[0-9a-f]{24}-[0-9a-f]{100,}|eyJhIjoi[\w+/=-]{80,}"),
    ("Heroku key", Sure, r"HRKU-[\w-]{30,}"),
    ("Vercel token", Sure, r"vc[aciprk]_[A-Za-z0-9]{24,}|vercel_blob_rw_\w{20,}"),
    ("Netlify token", Sure, r"nf[bcopu]_[\w-]{36,}"),
    ("Fly.io token", Sure, r"fm[12][ar]?_[\w+/=-]{60,}|fo1_[\w-]{40,}"),
    ("Supabase key", Sure, r"sb[pr]_[0-9a-f]{40}|sb_secret_[\w-]{20,}"),
    ("PlanetScale password", Sure, r"pscale_(?:tkn|pw|oauth)_[\w.=-]{30,}"),
    ("Neon key", Sure, r"napi_[a-z0-9]{40,}"),
    ("MongoDB key", Sure, r"mdb_sa_sk_[\w-]{30,}"),
    ("HashiCorp token", Sure, r"hv[bsr]\.[\w-]{24,}|\w{14}\.atlasv1\.[\w=-]{50,}"),
    ("Doppler token", Sure, r"dp\.(?:pt|st|ct|sa|said|scim|audit)\.[\w.-]{30,}"),
    ("Pulumi token", Sure, r"pul-[0-9a-f]{40}"),
    ("Databricks token", Sure, r"dapi[0-9a-f]{32}(?:-\d)?\b"),
    ("Tailscale key", Sure, r"tskey-[a-z]+-[\w-]{20,}"),
    ("Alibaba Cloud key", Weak, r"LTAI[A-Za-z0-9]{12,26}\b"),
    ("Tencent Cloud key", Weak, r"AKID[A-Za-z0-9]{32}\b"),
    ("Yandex key", Sure, r"AQVN[\w-]{35,}|t1\.[\w-]{20,}={0,2}\.[\w-]{86}={0,2}"),
    // Artificial intelligence
    ("Anthropic key", Sure, r"sk-ant-[\w-]{20,}"),
    ("OpenAI key", Sure, r"sk-(?:proj|svcacct|admin|None)-[\w-]{20,}|sk-\w{20}T3BlbkFJ\w{20,}"),
    ("OpenRouter key", Sure, r"sk-or-[\w-]{20,}"),
    ("Hugging Face token", Sure, r"(?:hf|api_org)_[A-Za-z0-9]{30,}"),
    ("Groq key", Sure, r"gsk_[A-Za-z0-9]{40,}"),
    ("xAI key", Sure, r"xai-[A-Za-z0-9]{40,}"),
    ("Perplexity key", Sure, r"pplx-[A-Za-z0-9]{40,}"),
    ("Replicate token", Sure, r"r8_[A-Za-z0-9]{30,}"),
    ("NVIDIA key", Sure, r"nvapi-[\w-]{50,}"),
    ("Pinecone key", Sure, r"pcsk_\w{40,}"),
    ("LangSmith key", Sure, r"lsv2_(?:pt|sk)_[0-9a-f]{32}_\w{8,}"),
    ("ElevenLabs key", Sure, r"sk_[0-9a-f]{48}\b"),
    ("Tavily key", Weak, r"tvly-[\w-]{20,}"),
    ("Cursor key", Sure, r"crsr_[0-9a-f]{40,}"),
    ("API key", Sure, r"sk-[A-Za-z0-9]{32,}"),
    ("API key", Weak, r"sk-[\w-]{20,}|[0-9a-f]{32}\.[A-Za-z0-9]{16}\b"),
    // Messages and mail
    ("Slack token", Sure, r"xox[a-eoprs](?:\.xox[bp])?-[\w-]{10,}|xapp-\d-[\w-]{20,}|xwfp-[\w-]{20,}"),
    ("Slack address", Sure, r"hooks\.slack(?:-gov)?\.com/(?:services|workflows|triggers)/([\w/+-]{20,})"),
    ("Discord token", Weak, r"[MNO][\w-]{23,27}\.[\w-]{6}\.[\w-]{27,}|mfa\.[\w-]{80,}"),
    ("Discord address", Sure, r"discord(?:app)?\.com/api/(?:v\d+/)?webhooks/\d+/([\w-]{50,})"),
    ("Teams address", Sure, r"webhook\.office\.com/webhookb2/([\w@/-]{50,})"),
    ("Telegram bot token", Sure, r"\d{8,10}:[\w-]{35}\b"),
    ("Twilio key", Sure, r"SK[0-9a-f]{32}\b"),
    ("SendGrid key", Sure, r"SG\.[\w-]{16,32}\.[\w-]{16,}"),
    ("Mailgun key", Sure, r"key-[0-9a-f]{32}\b"),
    ("Mailchimp key", Sure, r"[0-9a-f]{32}-us\d{1,2}\b"),
    ("Brevo key", Sure, r"x(?:keysib|smtpsib)-[0-9a-f]{64}-\w{16}"),
    ("Resend key", Weak, r"re_[A-Za-z0-9]{8}_[A-Za-z0-9]{20,}"),
    // Money and shops
    ("Stripe key", Sure, r"[sr]k_(?:live|test|prod)_\w{10,}|whsec_[\w+/=-]{20,}"),
    ("PayPal token", Sure, r"access_token\$(?:production|sandbox)\$\w{16}\$[0-9a-f]{32}"),
    ("Square token", Sure, r"sq0(?:atp|csp)-[\w-]{22,}"),
    ("Square token", Weak, r"EAAA[\w-]{60}\b"),
    ("Shopify token", Sure, r"shp(?:at|ca|pa|ss|it|ua)_[0-9a-fA-F]{32}"),
    ("Plaid token", Sure, r"access-(?:sandbox|development|production)-[0-9a-f-]{36}"),
    // Work, watching and social networks
    ("Notion key", Sure, r"ntn_\w{40,}|secret_[A-Za-z0-9]{43}\b"),
    ("Linear key", Sure, r"lin_(?:api|oauth)_\w{30,}"),
    ("Figma token", Sure, r"fig(?:d|[ou][rh]?)_[\w-]{30,}"),
    ("Airtable token", Sure, r"pat[A-Za-z0-9]{14}\.[0-9a-f]{64}"),
    ("HubSpot token", Sure, r"pat-[a-z]{2}\d-[0-9a-f-]{36}"),
    ("Dropbox token", Weak, r"sl\.(?:u\.)?[\w-]{100,}"),
    ("1Password token", Sure, r"ops_eyJ[\w+/=-]{100,}|A3-[A-Z0-9]{6}-[A-Z0-9]{6,11}(?:-[A-Z0-9]{5}){3,4}\b"),
    ("Mapbox key", Sure, r"sk\.eyJ[\w-]{20,}\.[\w-]{20,}"),
    ("Grafana token", Weak, r"gl(?:c|sa)_[\w+/=]{30,}"),
    ("Sentry token", Sure, r"sntry[su]_[\w+/=-]{40,}"),
    ("New Relic key", Sure, r"NR(?:AK|AA|II|IQ|JS|RA|SP)-[\w-]{20,}"),
    ("Dynatrace token", Sure, r"dt0[a-z]\d\d\.[A-Z0-9]{24}\.[A-Z0-9]{64}"),
    ("Facebook token", Weak, r"EAA[A-Za-z0-9]{80,}"),
    ("X (Twitter) token", Sure, r"A{18,}[A-Za-z0-9]+%[23][BFD][A-Za-z0-9%]{30,}"),
    ("access token", Weak, r"(?:apify_api|bb_live|dtn|e2b|fw|jina|tfp)_\w{24,}|ctx7sk-[\w-]{30,}"),
    // Used everywhere
    ("age key", Sure, r"(?i:AGE-SECRET-KEY-(?:PQ-)?1[0-9A-Z]{20,})"),
    // `-----BEGIN ... PRIVATE KEY` in Base64, as in the settings of Kubernetes
    ("private key", Sure, r"LS0tLS1CRUdJTi(?:BQUklWQVRF|BSU0EgUFJJVkFU|BFQyBQUklWQVRF|BEU0EgUFJJVkFU|BPUEVOU1NIIFBSSVZB|BFTkNSWVBURUQgUFJJVkFU|BQR1AgUFJJVkFU)[\w+/]{40,}={0,2}"),
    ("recovery key", Sure, r"(?:\d{6}-){7}\d{6}\b"),
    ("two-factor secret", Sure, r"otpauth://[!-~]{1,200}?[?&]secret=([A-Za-z2-7]{10,})"),
    ("wallet key", Sure, r"[tuvxyz]prv[1-9A-HJ-NP-Za-km-z]{100,}|nsec1[02-9ac-hj-np-z]{58}\b"),
    ("wallet key", Weak, r"(?:5[HJK][1-9A-HJ-NP-Za-km-z]{49}|[KL][1-9A-HJ-NP-Za-km-z]{51})\b"),
    ("login token", Sure, r"eyJ[\w-]{10,}(?:(?:\.[\w-]*){4}|\.eyJ[\w-]{10,}(?:\.[\w-]*)?|\.[\w-]{10,}\.[\w-]{10,})"),
    ("login token", Sure, r#"(?i:authorization["']?\s?[:=,]\s?["']?(?:bearer|token|bot|key|apikey)) {1,3}([\w.~+/=:-]{16,})"#),
    ("login token", Weak, r"(?i:bearer) {1,3}([\w.~+/=-]{20,})"),
    ("login token", Weak, r"(?i:cookie: ?)([\w.-]{1,60}=[\w%.~+/=:-]{16,}[\w%.~+/=:; -]*)"),
    // A name and a password in Base64. Without a capital in the middle it is a normal word.
    ("password", Sure, r#"(?i:authorization["']?\s?[:=,]\s?["']?basic) {1,3}([\w+/]*[a-z][A-Z0-9+/][\w+/]{2,}={0,2})"#),
    ("password", Sure, r#"(?:_auth|auth")\s?[:=]\s?"?([\w+/]*[a-z][A-Z0-9+/][\w+/]{6,}={0,2})"#),
    ("password", Sure, r#"curl\s(?:[\s!-~]{0,200}?\s)?(?:-u|--user)[\s=]["']?[\w.@-]{1,60}:([!#-&(-~]{3,})"#),
    ("password", Sure, r#"(?:mysql|mysqldump|mysqladmin|mariadb)\s(?:[ -~]{0,200}?\s)?-p["']?([!#-&(-~]{3,})"#),
    ("password", Sure, r#"(?:sshpass\s{1,3}-p\s?|-pass(?:in|out)?\s{1,3}pass:)["']?([!#-&(-~]{3,})"#),
    ("password", Sure, r#"ConvertTo-SecureString\s{1,3}(?:-String\s{1,3})?["']([!#-&(-~]{3,})["']"#),
    ("password", Sure, r"login\s{1,9}[!-~]{1,100}\s{1,9}password\s{1,9}([!-~]{3,100})"),
];

/// What may stand directly in front of a token: the edge of a word, or a line break, space or
/// sign that was written as an escape, as in JSON and in web addresses.
const BEFORE: &str = r"(?:\b|\\[nrt]|%(?:20|22|3[ADad]))";

fn formats(text: &str, found: &mut Vec<Hit>) {
    static ALL: LazyLock<Vec<(&str, Sign, Regex)>> = LazyLock::new(|| {
        let compile = |pattern: &str| {
            RegexBuilder::new(&format!("{BEFORE}({pattern})"))
                .unicode(false)
                .build()
                .expect("a fixed pattern that the tests use")
        };
        FORMATS
            .iter()
            .map(|(kind, sign, pattern)| (*kind, *sign, compile(pattern)))
            .collect()
    });
    for (kind, sign, regex) in ALL.iter() {
        for groups in regex.captures_iter(text) {
            let part = groups.get(2);
            let Some(token) = part.or(groups.get(1)) else {
                continue;
            };
            // A dot at the end belongs to the sentence.
            let value = token.as_str().trim_end_matches('.');
            let is_fake = is_masked(token.as_str()) || (part.is_some() && is_stand_in(value));
            if !is_fake && (*sign == Sure || is_random(value)) {
                found.push(Hit {
                    kind,
                    start: token.start(),
                    end: token.start() + value.len(),
                });
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Private keys

/// Private keys in text form, with their first and last line. The first line alone, as in a
/// program that looks for it, is no secret.
fn private_keys(text: &str, found: &mut Vec<Hit>) {
    static BEGIN: LazyLock<Regex> = LazyLock::new(|| {
        regex(
            "-----? ?BEGIN (?:[A-Z0-9]+ ){0,4}PRIVATE KEY(?: BLOCK)? ?-----?|\
             Private-Lines: [0-9]+",
        )
    });
    static BODY: LazyLock<Regex> = LazyLock::new(|| {
        // Line breaks may be written as `\n`, and in code every line may have quotes.
        let gap = r#"(?:[\s"'+,>|]|\\[nr])*"#;
        regex(&format!(
            "^{gap}(?:[A-Z][A-Za-z-]{{2,20}}: [ -~]{{1,120}}{gap}){{0,8}}\
             [A-Za-z0-9+/=]{{40,}}(?:{gap}[A-Za-z0-9+/=]{{20,}})*\
             (?:{gap}(?:[A-Za-z0-9+/=]{{1,76}}{gap}){{0,2}}-----? ?END [A-Z0-9 ]{{1,40}}-----?)?"
        ))
    });
    for begin in BEGIN.find_iter(text) {
        if let Some(body) = BODY.find(&text[begin.end()..]) {
            found.push(Hit {
                kind: "private key",
                start: begin.start(),
                end: begin.end() + body.end(),
            });
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Web and database addresses

/// Passwords in addresses such as `https://name:password@host`.
fn addresses(text: &str, found: &mut Vec<Hit>) {
    static LOGIN: LazyLock<Regex> = LazyLock::new(|| regex(r#"://([^\s/@:\[\]"'`<>\\]{0,100}):"#));
    static REST: LazyLock<Regex> = LazyLock::new(|| regex(r#"^[^\s"'`<>\\]{1,300}"#));
    // Everybody has `postgres:postgres@localhost` while developing, and `example.com` is no
    // real place.
    const HARMLESS: &[&str] = &["localhost", "127.", "0.0.0.0", "[::1]", "host.docker."];
    for groups in LOGIN.captures_iter(text) {
        let (Some(all), Some(name)) = (groups.get(0), groups.get(1)) else {
            continue;
        };
        let Some(rest) = REST.find(&text[all.end()..]).map(|rest| rest.as_str()) else {
            continue;
        };
        let server = rest.split(['/', '?', '#']).next().unwrap_or("");
        let is_port = server.bytes().all(|b| b.is_ascii_digit() || b == b',');
        // A password can contain a slash, although it should be written in another way then.
        let at = server.rfind('@').or_else(|| {
            rest.find('@')
                .filter(|at| !is_port && !rest[..*at].contains("//"))
        });
        let Some(at) = at else {
            continue;
        };
        let (password, host) = (&rest[..at], &rest[at + 1..]);
        let is_default =
            password == name.as_str() && HARMLESS.iter().any(|local| host.starts_with(local));
        let is_example = host.starts_with("example.") || host.contains(".example.");
        if password.len() >= 3 && !is_default && !is_example && !is_stand_in(password) {
            found.push(Hit {
                kind: "password",
                start: all.end(),
                end: all.end() + at,
            });
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Payment cards

/// Numbers of payment cards, alone or in the usual groups, with a valid check digit.
fn cards(text: &str, found: &mut Vec<Hit>) {
    static NUMBER: LazyLock<Regex> =
        LazyLock::new(|| regex(r"(?-u:\b)[0-9]{4,19}(?:[ -][0-9]{1,19})*"));
    // Long numbers without groups: where they are, and whether they can be a card.
    let mut long: Vec<(Range<usize>, bool)> = Vec::new();
    for number in NUMBER.find_iter(text) {
        let before = text[..number.start()].chars().next_back();
        let after = text[number.end()..].chars().next();
        if before.is_some_and(|c| "./#-".contains(c))
            || after.is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            continue;
        }
        let mut groups: Vec<Range<usize>> = Vec::new();
        let mut start = number.start();
        for group in number.as_str().split([' ', '-']) {
            groups.push(start..start + group.len());
            start += group.len() + 1;
        }
        for group in &groups {
            if (14..=19).contains(&group.len()) {
                long.push((group.clone(), is_card(&text[group.clone()])));
            }
        }
        let mut add = |cards: &[Range<usize>]| {
            let card = cards[0].start..cards[cards.len() - 1].end;
            if is_card(&text[card.clone()]) {
                found.push(Hit {
                    kind: "card number",
                    start: card.start,
                    end: card.end,
                });
            }
        };
        groups
            .windows(3)
            .filter(|three| matches!([three[0].len(), three[1].len()], [4, 6]))
            .for_each(&mut add);
        for fours in groups.chunk_by(|a, b| a.len() == 4 && b.len() == 4) {
            // More groups of four mean that this is a table of numbers.
            if fours.len() <= 6 {
                fours.windows(4).for_each(&mut add);
            }
        }
    }
    // In a table of long numbers some look like a card by chance.
    for (at, (number, is_card)) in long.iter().enumerate() {
        let is_near =
            |other: &Range<usize>| other.start < number.end + 40 && number.start < other.end + 40;
        let is_in_table = [at.checked_sub(1), at.checked_add(1)]
            .into_iter()
            .flatten()
            .filter_map(|other| long.get(other))
            .any(|(other, is_card)| !is_card && is_near(other));
        if *is_card && !is_in_table {
            found.push(Hit {
                kind: "card number",
                start: number.start,
                end: number.end,
            });
        }
    }
}

/// Has it the first digits, the length and the check digit of a payment card?
fn is_card(number: &str) -> bool {
    let digits: Vec<u32> = number.chars().filter_map(|c| c.to_digit(10)).collect();
    let first = |count| {
        let first = digits.iter().take(count);
        first.fold(0, |all, digit| all * 10 + digit)
    };
    let is_known = match digits.len() {
        14 => matches!(first(2), 36 | 38 | 39) || matches!(first(3), 300..=305),
        15 => matches!(first(2), 34 | 37),
        16 => {
            first(1) == 4
                || matches!(first(2), 50..=58 | 62 | 65 | 67)
                || matches!(first(3), 644..=649)
                || matches!(first(4), 2200..=2204 | 2221..=2720 | 3528..=3589 | 6011)
        }
        19 => first(2) == 62,
        _ => false,
    };
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(place, digit)| match (place % 2, digit * 2) {
            (0, _) => *digit,
            (_, double) if double > 9 => double - 9,
            (_, double) => double,
        })
        .sum();
    is_known && sum.is_multiple_of(10)
}

// ---------------------------------------------------------------------------------------------
// Recovery phrases

/// Twelve or more words in a row from the list that wallets use for recovery phrases. The list
/// has no `the`, `a`, `of`, `to`, `and` or `is`, so normal sentences do not get that far.
fn recovery_phrases(text: &str, found: &mut Vec<Hit>) {
    static WORDS: LazyLock<HashSet<&str>> =
        LazyLock::new(|| RECOVERY_WORDS.split_ascii_whitespace().collect());
    static WORD: LazyLock<Regex> = LazyLock::new(|| regex(r"[A-Za-z]+"));
    let mut runs: Vec<(Range<usize>, Vec<&str>)> = Vec::new();
    for word in WORD.find_iter(text) {
        let Some(known) = WORDS.get(word.as_str().to_ascii_lowercase().as_str()) else {
            continue;
        };
        match runs.last_mut() {
            Some((run, words)) if is_between_words(&text[run.end..word.start()]) => {
                run.end = word.end();
                words.push(known);
            }
            Some(last) if last.1.len() < 12 => *last = (word.range(), vec![known]),
            _ => runs.push((word.range(), vec![known])),
        }
    }
    for (run, words) in runs {
        // `true, false, true, ...` repeats itself, and the word list itself is sorted.
        let different: HashSet<&&str> = words.iter().collect();
        if words.len() >= 12 && different.len() >= 8 && !words.is_sorted() {
            found.push(Hit {
                kind: "recovery phrase",
                start: run.start,
                end: run.end,
            });
        }
    }
}

/// White space, commas and numbers as in `1. first 2. second`. A dot without a number ends a
/// sentence.
fn is_between_words(gap: &str) -> bool {
    gap.len() <= 12
        && gap
            .chars()
            .all(|c| c.is_whitespace() || c.is_ascii_digit() || ",;.:)(|*-\"'`#".contains(c))
        && (!gap.contains(['.', ':']) || gap.contains(|c: char| c.is_ascii_digit()))
}

// ---------------------------------------------------------------------------------------------
// Values with a name

/// Who made up a value decides what it looks like.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Author {
    /// Passwords. People also choose short words.
    Person,
    /// Digits only.
    Digits,
    /// A person or a machine. Names of settings are common here as well: `secret: my-login`.
    Anyone,
    /// Keys and tokens. They are long and random.
    Machine,
}

/// Names in front of a secret, in many languages.
const NAMES: &[(&str, Author, &str)] = &[
    (
        "password",
        Author::Person,
        "(?i)(?:db|user|root|admin|sudo|wifi|mail|smtp|ftp|ssh|sql|require)?\
         pass(?:words?|phrase|code|wd|wort|wörter)?|pwd|pw|psw|psk|mdp|kennwort|mot de passe|\
         palavra[ -]passe|senha|contrase[ñn]a|clave (?:de acceso|del? wi-?fi|secreta)|\
         wachtwoord(?:en)?|passord(?:et)?|lösenord(?:et)?|adgangskoden?|salasana(?:ni)?(?: on)?|\
         has[łl]o|heslo|lozink[ae]|parol[aă]|parola(?:m|nız)|şifre(?:m|si|niz)?|\
         jelsz(?:ó|avam)|κωδικός|парол(?:ь|я|ем)|парола|密码|密碼|口令|パスワード|비밀번호|mật khẩu|\
         kata sandi|รหัสผ่าน|पासवर्ड|كلمة (?:المرور|السر|مرور|سر)|رمز عبور|סיסמה|סיסמא",
    ),
    (
        "PIN",
        Author::Digits,
        "(?i)pin(?:[ -]?(?:code|number|nummer))?|puk|cvv2?|cvc2?|暗証番号|الرقم السري|\
         (?:alarm|door|gate|entry|access|security|safe|locker|unlock|garage|sim|tür)[ -]?code",
    ),
    ("secret", Author::Anyone, "(?i)secret|geheimnis|секрет"),
    (
        "access token",
        Author::Machine,
        "(?i)token|jeton|токен|令牌|トークン|토큰",
    ),
    (
        "key",
        Author::Machine,
        "(?i)(?:api|access|secret|private|auth|account|encryption|signing|master|shared|service|\
         client|consumer|license|licence|product|recovery|backup|webhook|deploy|subscription|app|\
         admin)[ _.-]?key|(?-i:[A-Z0-9]_KEY)|schlüssel|clé|clave|chave|chiave|ключ|密钥|密鑰|\
         キー|키|مفتاح",
    ),
];

/// What connects a name with its value.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Link {
    /// `password=`, `--password `
    Assign,
    /// `password: str = `. Languages with this put text in quotes.
    Typed,
    /// `<password>`
    Tag,
    /// `password: `
    Colon,
    /// `my password is `, `the password for the server: `
    Is,
    /// `password - `, `password `. The value has to be convincing by itself.
    Loose,
}

static LINKS: LazyLock<Vec<(Link, Regex)>> = LazyLock::new(|| {
    // `is` in several languages
    let is = "is|was|ist|lautet|est|es|és|é|è|jest|to|är|er|je|este|adalah|là|είναι|это|هي|هو|היא";
    let by = "for|of|to|on|at|from|in|used|has|was|which|that|fürs?|vom|von|zum|zur|beim|pour|\
              du|del?|des|para|d[aio]|dell[ao]|per|voor|van|do|для|от|к";
    let end = r"(?:\s{0,2}[:：=]|\s)[\s*_]{0,20}";
    let any = r"(?:[^.!?:=\n]|\.\S)";
    [
        (
            Link::Typed,
            r#"^["'`?]{0,2}[ \t]{0,20}:[ \t]{0,3}[A-Za-z0-9_&<>\[\]|. ]{1,40}[ \t]=[ \t]{0,20}"#
                .to_owned(),
        ),
        (
            Link::Assign,
            r#"^[0-9]{0,2}[\\"'`\])*_?!]{0,5}\s{0,20}(?::=|=>|={1,3})[\s*_]{0,20}"#.to_owned(),
        ),
        // `<add key="password" value="...">`
        (Link::Assign, r#"^["']\s{1,5}(?i:value)\s?=\s?"#.to_owned()),
        (Link::Tag, "^>".to_owned()),
        (
            Link::Colon,
            r#"^[0-9]{0,2}[\\"'`\]*_?!]{0,5}\s{0,10}(?:\s\([^()\n]{1,40}\)\s{0,3})?[:：][\s*_]{0,20}"#
                .to_owned(),
        ),
        (
            Link::Is,
            format!(
                "^(?i)[*_\"'`]{{0,3}}(?:\\s{{0,3}}(?:是|为|為|は|는|은|คือ)|\\s{{1,3}}(?:{is})\
                 (?:\\s{{1,3}}(?:now|still|currently|just|simply|jetzt|maintenant|ahora|agora))?\
                 (?:\\s{{0,2}}[:：=]|\\s))[\\s*_]{{0,20}}"
            ),
        ),
        // `password for the admin account is`
        (
            Link::Is,
            format!(
                "^(?i)[*_\"'`]{{0,3}}\\s{{1,3}}(?:{by})\\s{any}{{0,60}}?\
                 (?:\\s{{0,3}}[:：=][\\s*_]{{0,20}}|\\s(?:{is}){end})"
            ),
        ),
        (
            Link::Loose,
            format!("^(?i)[*_\"'`]{{0,3}}\\s{{1,3}}{any}{{1,60}}?\\s(?:{is}){end}"),
        ),
        (
            Link::Loose,
            r#"^[*_"'`]{0,3}(?:\s{1,3}[^\s.!?:=,;"'(){}\[\]<>]{1,20}){1,5}\s{0,3}[:：][\s*_]{0,20}"#
                .to_owned(),
        ),
        (
            Link::Loose,
            r"^[*_`]{0,3}\s{0,3}(?:->|→|-|–|—|\|)\s{1,3}[*_]{0,3}".to_owned(),
        ),
        (Link::Loose, r#"^\\?["'],\s{0,3}"#.to_owned()),
        (Link::Loose, r"^[ \t]{1,3}[*_]{0,3}".to_owned()),
    ]
    .into_iter()
    .map(|(link, pattern)| (link, regex(&pattern)))
    .collect()
});

/// Longest value that is looked at.
const MAX_VALUE: usize = 8192;

/// Longest value inside of another one that was read already. Without this limit, a long text
/// like `pwd=(pwd=(pwd=(` would be read again and again.
const MAX_INNER_VALUE: usize = 512;

fn named_values(text: &str, found: &mut Vec<Hit>) {
    static ALL_NAMES: LazyLock<Vec<(&str, Author, Regex)>> = LazyLock::new(|| {
        NAMES
            .iter()
            .map(|(kind, author, pattern)| (*kind, *author, regex(pattern)))
            .collect()
    });
    for (kind, author, names) in ALL_NAMES.iter() {
        let mut done = 0;
        let mut read = 0;
        for name in names.find_iter(text) {
            if name.start() < done || !is_whole_name(text, &name.range()) {
                continue;
            }
            let longest = if name.start() < read {
                MAX_INNER_VALUE
            } else {
                MAX_VALUE
            };
            let rest = &text[name.end()..text.floor_char_boundary(name.end() + 160)];
            for (link, regex) in LINKS.iter() {
                let Some(between) = regex.find(rest) else {
                    continue;
                };
                let start = name.end() + between.end();
                let place = Place::new(text, name.range(), *link, start, longest);
                read = read.max(place.value.end);
                if place.is_secret(*author) {
                    done = place.value.end;
                    found.push(Hit {
                        kind,
                        start: place.value.start,
                        end: place.value.end,
                    });
                    break;
                }
            }
        }
    }
}

/// `pass` is a name in `db_pass` and `dbPass`, but not in `bypass` or `BYPASS`.
fn is_whole_name(text: &str, name: &Range<usize>) -> bool {
    let before = text[..name.start].chars().next_back();
    let starts_big = text[name.start..].starts_with(|c: char| c.is_ascii_uppercase());
    name.len() > 4 || before.is_none_or(|c| !c.is_alphabetic() || c.is_lowercase() && starts_big)
}

/// A value and everything around it that helps to judge it.
struct Place<'a> {
    text: &'a str,
    name: &'a str,
    link: Link,
    value: Range<usize>,
    is_quoted: bool,
    /// Does the text say whose it is, as in `my password`?
    is_mine: bool,
    /// Is there no space between the name and the value?
    is_tight: bool,
    /// There can hardly be anything but the real value here, so an ordinary word counts too.
    is_plain: bool,
}

impl<'a> Place<'a> {
    fn new(text: &'a str, name: Range<usize>, link: Link, start: usize, longest: usize) -> Self {
        let rest = &text[start..text.floor_char_boundary(start + longest)];
        let (mut value, is_quoted) = read_value(rest);
        if !is_quoted && text[name.clone()].to_ascii_lowercase().ends_with("phrase") {
            let sentence = rest
                .split(['\n', '.', ',', ';'])
                .next()
                .unwrap_or("")
                .trim_end();
            if is_passphrase(sentence) {
                value = 0..sentence.len();
            }
        }
        let value = start + value.start..start + value.end;

        let near = text.floor_char_boundary(name.start.saturating_sub(40));
        let before = &text[near..name.start];
        let is_option = before
            .rsplit(char::is_whitespace)
            .next()
            .is_some_and(|word| word.starts_with('-'));
        let owner = before
            .trim_end()
            .rsplit(|c: char| !c.is_alphanumeric())
            .next()
            .unwrap_or("")
            .to_lowercase();
        let is_mine = OWNERS.split_ascii_whitespace().any(|word| word == owner);
        let is_last = text[value.end..]
            .trim_start_matches(['"', '\'', '`', '*', '_', '.', '!', ' ', '\t', '\r'])
            .chars()
            .next()
            .is_none_or(|c| c == '\n');
        let is_tight = !text[name.end..value.start].contains(char::is_whitespace);
        let name = &text[name];
        let is_variable = name.bytes().all(|b| b.is_ascii_uppercase());

        let link = if link == Link::Loose && is_option {
            Link::Assign
        } else {
            link
        };
        let is_plain = match link {
            Link::Loose => false,
            _ if is_quoted => true,
            Link::Assign => is_option || is_tight && (is_variable || is_last),
            Link::Colon => is_last,
            Link::Is => is_mine && is_last,
            Link::Typed | Link::Tag => true,
        };
        Self {
            text,
            name,
            link,
            value,
            is_quoted,
            is_mine,
            is_tight,
            is_plain,
        }
    }

    fn is_secret(&self, author: Author) -> bool {
        let value = &self.text[self.value.clone()];
        let after = &self.text[self.value.end..];
        let is_possible = match self.link {
            Link::Typed => self.is_quoted,
            Link::Tag => after.starts_with("</"),
            _ if self.is_quoted => true,
            // The next name or a type: `password:` with `user1:` below it, `password: Type = `,
            // `password: Box<str>`
            _ => {
                let is_type =
                    after.starts_with('<') && !after.starts_with("</") && !after.starts_with("<br");
                !is_type && !after.trim_start_matches(' ').starts_with([':', '='])
            }
        };
        let is_real = match author {
            Author::Person => self.is_password(value),
            Author::Digits => {
                let is_short = self.name.to_ascii_lowercase().starts_with("cv");
                let digits = value.trim_matches(['#', '*']);
                (if is_short { 3 } else { 4 }..=8).contains(&digits.len())
                    && digits.bytes().all(|b| b.is_ascii_digit())
                    && (self.link != Link::Loose || self.name == "PIN")
            }
            Author::Anyone => {
                let is_word = value.len() >= 6 && value.bytes().all(|b| b.is_ascii_lowercase());
                is_token(value, 8)
                    || self.is_plain && self.link != Link::Is && is_word && !is_quality(value)
            }
            Author::Machine => is_token(value, if self.is_plain { 10 } else { 16 }),
        };
        is_possible && is_real && !is_stand_in(value) && !self.is_code(value)
    }

    /// Would a person use this as a password?
    fn is_password(&self, value: &str) -> bool {
        static UNIT: LazyLock<Regex> = LazyLock::new(|| {
            regex(
                "(?i)^[\"'` +-]{0,3}(?:char|digit|letter|symbol|word|bit|byte|day|hour|min|sec|\
                 time|zeichen|caract|символ|字|文字|자)",
            )
        });
        static DATE_OR_NUMBER: LazyLock<Regex> =
            LazyLock::new(|| regex(r"^[0-9]{1,4}(?:[-/.:, –][0-9]{1,4}){1,5}$|^[0-9.,]+%?$"));
        let value = value.trim_end_matches(['!', '?']);
        let letters = value.chars().filter(|c| c.is_alphabetic()).count();
        let digits = value.chars().filter(char::is_ascii_digit).count();
        let is_sign = |c: &char| !c.is_alphanumeric() && !" -_'’./,:".contains(*c);
        let signs = value.chars().filter(is_sign).count();
        // In English, `pass` is mostly a verb: `pass it on`
        let is_verb = self.name.eq_ignore_ascii_case("pass");
        if value.chars().count() < 4
            || TERM.is_match(value)
            || is_verb && (self.link == Link::Loose || self.link == Link::Is && !self.is_mine)
        {
            return false;
        }
        if value.contains(char::is_whitespace) {
            return self.link != Link::Loose && is_passphrase(value);
        }
        match (letters, digits, signs) {
            (0, _, 0) if value.len() == digits => {
                // `password: 1234 characters`, or a number of tests that pass
                self.link != Link::Loose
                    && !is_verb
                    && digits <= 20
                    && !UNIT.is_match(&self.text[self.value.end..])
            }
            (0, _, _) => self.is_plain && !DATE_OR_NUMBER.is_match(value),
            (_, 0, 0) => {
                self.is_plain
                    && letters >= 5
                    && !self.is_caption(value)
                    && (self.is_quoted || !is_quality(value))
            }
            // `password must8`
            _ => self.link != Link::Loose || digits > 0 && letters > 0 && value.len() >= 6,
        }
    }

    /// A text on the screen in some language, or the name of a type: `password: Passwort`,
    /// `password: SecretStr`.
    fn is_caption(&self, value: &str) -> bool {
        let starts_big = value.starts_with(|c: char| c.is_ascii_uppercase());
        let has_hump = value
            .as_bytes()
            .windows(2)
            .any(|two| two[0].is_ascii_lowercase() && two[1].is_ascii_uppercase());
        self.link != Link::Is
            && (!value.is_ascii()
                || self.is_quoted && starts_big && value.bytes().any(|b| b.is_ascii_lowercase())
                || !self.is_quoted && has_hump)
    }

    /// Does it point to the value instead of being it, like a path, an address or a piece of
    /// code? The public address of a wallet is no secret either.
    fn is_code(&self, value: &str) -> bool {
        static POINTER: LazyLock<Regex> = LazyLock::new(|| {
            regex(
                "^(?:[~.]{0,2}/|[A-Za-z]:[\\\\/]|(?i:https?|op|file)://|\
                 (?i:arn|env|vault|ssm|file|keychain|keyring|secret|ref|sha256|sha512|sha1|md5):|\
                 sha(?:256|384|512)-|0x[0-9A-Fa-f]{40}$|\
                 [A-Za-z0-9_.+-]+@[A-Za-z0-9-]+(?:\\.[A-Za-z0-9-]+)*\\.[A-Za-z]{2,}$)|\
                 \\.(?:pem|key|crt|cer|p12|pfx|jks|json|ya?ml|toml|txt|env|ini|conf|cfg|md|[jt]s|py|\
                 rb|rs|go|java|php|html)$",
            )
        });
        let is_name = |part: &str| {
            part.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        };
        let has_code_signs = || {
            value.contains(['(', '[', '{'])
                || value.contains("::")
                || value.contains("->")
                || value.strip_prefix('!').is_some_and(is_name)
                || value.contains('.') && value.split('.').all(is_name)
                || self.link == Link::Loose && value.contains('=')
                || self.link == Link::Assign && !self.is_tight && self.is_expression(value)
        };
        POINTER.is_match(value) || !self.is_quoted && self.link != Link::Is && has_code_signs()
    }

    /// `password = pair.0;` or `password = entry1.read()`, with the point on the next line
    fn is_expression(&self, value: &str) -> bool {
        let after = &self.text[self.value.end..];
        let next = after.trim_start().strip_prefix('.').unwrap_or("");
        value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
            && (after.starts_with([';', ')']) || next.starts_with(|c: char| c.is_ascii_lowercase()))
    }
}

/// The place of the value at the beginning of `rest`, and whether it has quotes around it.
fn read_value(rest: &str) -> (Range<usize>, bool) {
    let is_escaped = rest.starts_with('\\');
    let inner = rest.trim_start_matches('\\');
    // Some programming languages have letters in front of a quote, as in `b"..."`.
    let bare = inner.trim_start_matches(['b', 'r', 'u', 'f', 'B', 'R', 'U', 'F']);
    let inner = if inner.len() - bare.len() <= 2 {
        bare
    } else {
        inner
    };
    let mut chars = inner.chars();
    let close: &[char] = match chars.next() {
        Some('"') => &['"'],
        Some('\'') => &['\''],
        Some('`') => &['`'],
        Some('“' | '„') => &['”', '“'],
        Some('«') => &['»'],
        Some('‘') => &['’'],
        Some('「') => &['」'],
        _ => return (0..bare_value(rest), false),
    };
    let start = rest.len() - chars.as_str().len();
    let mut skip = false;
    for (at, c) in rest[start..].char_indices() {
        if skip {
            skip = false;
        } else if c == '\n' {
            break;
        } else if c == '\\' && !is_escaped {
            skip = true;
        } else if close.contains(&c) {
            let value = &rest[start..start + at];
            let value = if is_escaped {
                value.trim_end_matches('\\')
            } else {
                value
            };
            return (start..start + value.len(), true);
        }
    }
    // The second quote is missing, perhaps because the text was cut.
    (start..start + bare_value(&rest[start..]), false)
}

/// How many bytes belong to a value without quotes?
fn bare_value(rest: &str) -> usize {
    let end = rest
        .char_indices()
        .find(|(at, c)| ends_value(*c, &rest[at + c.len_utf8()..]))
        .map_or(rest.len(), |(at, _)| at);
    rest[..end]
        .trim_end_matches(['.', ',', ';', ':', ')', ']', '}', '*'])
        .len()
}

/// Does a value without quotes end at this character?
fn ends_value(c: char, after: &str) -> bool {
    match c {
        '"' | '\'' | '`' | '<' | '>' | '|' => true,
        // Chinese and Japanese have no spaces between words, and Korean adds endings.
        '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}' => true,
        '\u{ff00}'..='\u{ff65}' => true,
        // Written escapes, as in JSON inside of JSON.
        '\\' => after.starts_with(['n', 'r', 't', '"', '\'', '\\']),
        // The next setting: `password=...;server=...` or `password=...&name=...`
        ',' | ';' | '&' => {
            let next: String = after.chars().take_while(|c| *c != '=').take(41).collect();
            after.is_empty()
                || after.starts_with(char::is_whitespace)
                || next.len() < after.len()
                    && next.chars().count() <= 40
                    && next
                        .chars()
                        .all(|c| c.is_alphanumeric() || " _.-".contains(c))
        }
        _ => c.is_whitespace(),
    }
}

// ---------------------------------------------------------------------------------------------
// Judging a value

/// Hidden or shortened on purpose, such as `xxxx`, `****` or `abc...`, or marked as an example.
fn is_masked(value: &str) -> bool {
    const SIGNS: &str = "xxxx XXXX **** ... … •• your Your YOUR example Example EXAMPLE \
                         placeholder PLACEHOLDER redacted REDACTED";
    value.chars().all(|c| "xX*.…•●·_-#?=+/ 0".contains(c))
        || SIGNS.split(' ').any(|sign| value.contains(sign))
}

/// Something that only stands for the real value: `<your key>`, `${TOKEN}`, `changeme`.
fn is_stand_in(value: &str) -> bool {
    static SIGN: LazyLock<Regex> = LazyLock::new(|| {
        regex(
            "^[<{\\[(«]|[$#%]\\{|\\$\\(|\\{\\{|%\\(|<%|%s|\\{[A-Za-z0-9_.:]*\\}|\
             (?i:change|replace|insert)[ _.-]?(?i:me|this|it|in|with|your|here|before)|\
             (?i:dummy|sample|fake|todo|removed)|\
             ^[$%@:&](?:env:)?(?:[A-Za-z_]+|[A-Z0-9_]+)%?$",
        )
    });
    is_masked(value) || SIGN.is_match(value) || is_ordinary(value)
}

/// Technical terms that have letters and digits like a password.
static TERM: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        "(?i)^(?:(?:sha|md|base|utf|aes|rsa|ed|x|p|ipv|https?/?|tls|u|i|f|k|int|uint|float|es|h|v|rfc|\
         oauth|argon|bcrypt|scrypt|pbkdf|python|java|node|win|varchar|uuid|crc|pkcs#?)\
         [ -]?[0-9]{1,4}(?:[._-][0-9a-z]{1,8}){0,3}[a-z]{0,3}|\
         [0-9][0-9.,]*[ +-]?(?:st|nd|rd|th|[a-z]?i?b|m?s|min|h|d|w|x|px|pt|em|%|k|m|bits?|bytes?|\
         chars?|characters?|digits?|letters?|symbols?|words?|days?|weeks?|months?|years?|hours?|\
         minutes?|seconds?|times?|password)|\
         -?(?:0x[0-9a-f_]+|[0-9][0-9_]*)_?(?:[iuf](?:8|16|32|64|128|size)|[ul]{1,3})|\
         0x[0-9a-f_]{1,16}|\
         [0-9]{4}-[0-9]{2}-[0-9]{2}(?:[t_][0-9:.,+-]*z?)?)$",
    )
});

/// Several plain words that are no sentence, such as `correct horse battery staple`.
fn is_passphrase(value: &str) -> bool {
    static FORM: LazyLock<Regex> =
        LazyLock::new(|| regex("^[a-z]{3,10}(?:[ -][a-z]{3,10}){3,11}$"));
    if !FORM.is_match(value) {
        return false;
    }
    let words: Vec<&str> = value.split([' ', '-']).collect();
    let ordinary = words.iter().filter(|word| is_ordinary(word)).count();
    ordinary * 2 < words.len()
        && !words
            .iter()
            .any(|word| SENTENCE_WORDS.split_ascii_whitespace().any(|w| w == *word))
}

/// Words that say how a password is: `the password is expired`, `password: mandatory`.
fn is_quality(word: &str) -> bool {
    const ENDINGS: &str =
        "ed ing able ible ive ous ful less ly ent ant al ory ary ic ure ate ort elt iert isch";
    ENDINGS.split(' ').any(|ending| word.ends_with(ending))
}

/// Long and random enough to be made by a machine?
fn is_token(value: &str, least: usize) -> bool {
    value.len() >= least
        && value.bytes().all(|b| b.is_ascii_graphic())
        && !TERM.is_match(value)
        && is_random(value)
}

/// Letters and digits without a pattern. `my-project-name-2` is a name, `q7Xb29fKd0` is not.
fn is_random(value: &str) -> bool {
    let bytes = value.as_bytes();
    let different: HashSet<&u8> = bytes.iter().collect();
    let is_turn = |two: &&[u8]| {
        two[0].is_ascii_alphanumeric()
            && two[1].is_ascii_alphanumeric()
            && two[0].is_ascii_digit() != two[1].is_ascii_digit()
    };
    bytes.iter().any(u8::is_ascii_alphabetic)
        && bytes.iter().any(u8::is_ascii_digit)
        && different.len() >= 5
        && !is_name(value)
        && (bytes.windows(2).filter(is_turn).count() >= 4
            || letters_in_words(value) * 5 < value.len() * 3)
}

/// Parts like `node18`, `2024` or `4o` with signs between them.
fn is_name(value: &str) -> bool {
    value
        .split(|c: char| !c.is_ascii_alphanumeric())
        .all(|part| {
            let start = part.trim_end_matches(|c: char| c.is_ascii_digit());
            let number = part.trim_end_matches(|c: char| c.is_ascii_alphabetic());
            start.bytes().all(|b| b.is_ascii_alphabetic())
                || part.len() - number.len() <= 2 && number.bytes().all(|b| b.is_ascii_digit())
        })
}

/// How many letters belong to parts that can be read aloud, such as `project` in `myProject2`.
fn letters_in_words(value: &str) -> usize {
    let is_vowel = |b: &u8| b"aeiouyAEIOUY".contains(b);
    value
        .as_bytes()
        .chunk_by(|a, b| {
            a.is_ascii_alphabetic()
                && b.is_ascii_alphabetic()
                && !(a.is_ascii_lowercase() && b.is_ascii_uppercase())
        })
        .filter(|part| {
            part.len() >= 4
                && part.iter().all(u8::is_ascii_alphabetic)
                && part.split(is_vowel).all(|between| between.len() <= 3)
                && part
                    .split(|b| !is_vowel(b))
                    .all(|between| between.len() <= 2)
        })
        .map(<[u8]>::len)
        .sum()
}

/// Is it made only of words that people write where a password would be, like `mypassword`,
/// `not-set` or `string`?
fn is_ordinary(value: &str) -> bool {
    static WORDS: LazyLock<Vec<&str>> =
        LazyLock::new(|| ORDINARY_WORDS.split_ascii_whitespace().collect());
    let letters: String = value
        .chars()
        .filter(|c| !c.is_ascii_punctuation() && *c != ' ')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if letters.len() > 60 {
        return false;
    }
    // Which places can be reached from the start by whole words?
    let mut reached = vec![false; letters.len() + 1];
    reached[0] = true;
    for at in 0..letters.len() {
        if reached[at] {
            for word in WORDS
                .iter()
                .filter(|word| letters[at..].starts_with(**word))
            {
                reached[at + word.len()] = true;
            }
        }
    }
    reached[letters.len()]
}

const ORDINARY_WORDS: &str = "
admin all always an and any api app are args as ask at auth bad bar base baz be been blank body
bool boolean but by bytes can case changed char check checked clear click client complex config
confirm confirmed correct creds credential credentials ctx current data database db default demo dev
different disabled do does easy empty enabled encrypted enter env environment error expired false
field fields file fine foo for forgot forgotten form from generated get given goes good guest has
hash hashed have header here hidden hint host if in incorrect input insecure int invalid is it key
known last length like link local login long lost manager match me min missing must my name needed
new next nil no none not null number obj object of off old on one only optional options or our out
outdated owner param params pass passcode passphrase password passwd path plain please policy postgres
private prod production prompt protected provided public pw pwd query random read ready required res
result reset request req revoked right root row safe salted same saved schema secret secrets secure
see self sent sensitive server service session set settings shared short should simple so some staging
state still stored str string strong super temp test testing text than that the their then there these they
this tmp to token too true type undefined unique unknown unsafe unset update updated url use used user
username users using valid validator value values var varchar variable vault very via was we weak what
when where which will with word wrong yes you your
adgangskode contrasena falsch geheim haslo heslo kennwort lozinka parola passord passwort salasana
senha sicher siehe unsicher vergessen wachtwoord
";

/// Words in front of `password` that say whose it is. Then an ordinary word after `is` is most
/// likely the password itself.
const OWNERS: &str = "
my our wifi fi wlan router mein meine unser unsere mon notre mi nuestra minha nossa mia nostra mijn
onze moje moja min mitt vår мой наш
";

/// Words of sentences that are not in passphrases.
const SENTENCE_WORDS: &str = "
about after again also and anywhere are ask because been before but can cannot could did does ever
every everywhere from had has have here how into its keep kept lives may might must never not only
our over see should some stored than that the their them then there these they this those under use
used using very was were what when where which while who will with without would written yet you your
";

/// The English word list of BIP-39, the standard for recovery phrases.
const RECOVERY_WORDS: &str = "
abandon ability able about above absent absorb abstract absurd abuse access accident account
accuse achieve acid acoustic acquire across act action actor actress actual adapt add addict
address adjust admit adult advance advice aerobic affair afford afraid again age agent agree ahead
aim air airport aisle alarm album alcohol alert alien all alley allow almost alone alpha already
also alter always amateur amazing among amount amused analyst anchor ancient anger angle angry
animal ankle announce annual another answer antenna antique anxiety any apart apology appear apple
approve april arch arctic area arena argue arm armed armor army around arrange arrest arrive arrow
art artefact artist artwork ask aspect assault asset assist assume asthma athlete atom attack
attend attitude attract auction audit august aunt author auto autumn average avocado avoid awake
aware away awesome awful awkward axis baby bachelor bacon badge bag balance balcony ball bamboo
banana banner bar barely bargain barrel base basic basket battle beach bean beauty because become
beef before begin behave behind believe below belt bench benefit best betray better between beyond
bicycle bid bike bind biology bird birth bitter black blade blame blanket blast bleak bless blind
blood blossom blouse blue blur blush board boat body boil bomb bone bonus book boost border boring
borrow boss bottom bounce box boy bracket brain brand brass brave bread breeze brick bridge brief
bright bring brisk broccoli broken bronze broom brother brown brush bubble buddy budget buffalo
build bulb bulk bullet bundle bunker burden burger burst bus business busy butter buyer buzz
cabbage cabin cable cactus cage cake call calm camera camp can canal cancel candy cannon canoe
canvas canyon capable capital captain car carbon card cargo carpet carry cart case cash casino
castle casual cat catalog catch category cattle caught cause caution cave ceiling celery cement
census century cereal certain chair chalk champion change chaos chapter charge chase chat cheap
check cheese chef cherry chest chicken chief child chimney choice choose chronic chuckle chunk
churn cigar cinnamon circle citizen city civil claim clap clarify claw clay clean clerk clever
click client cliff climb clinic clip clock clog close cloth cloud clown club clump cluster clutch
coach coast coconut code coffee coil coin collect color column combine come comfort comic common
company concert conduct confirm congress connect consider control convince cook cool copper copy
coral core corn correct cost cotton couch country couple course cousin cover coyote crack cradle
craft cram crane crash crater crawl crazy cream credit creek crew cricket crime crisp critic crop
cross crouch crowd crucial cruel cruise crumble crunch crush cry crystal cube culture cup cupboard
curious current curtain curve cushion custom cute cycle dad damage damp dance danger daring dash
daughter dawn day deal debate debris decade december decide decline decorate decrease deer defense
define defy degree delay deliver demand demise denial dentist deny depart depend deposit depth
deputy derive describe desert design desk despair destroy detail detect develop device devote
diagram dial diamond diary dice diesel diet differ digital dignity dilemma dinner dinosaur direct
dirt disagree discover disease dish dismiss disorder display distance divert divide divorce dizzy
doctor document dog doll dolphin domain donate donkey donor door dose double dove draft dragon
drama drastic draw dream dress drift drill drink drip drive drop drum dry duck dumb dune during
dust dutch duty dwarf dynamic eager eagle early earn earth easily east easy echo ecology economy
edge edit educate effort egg eight either elbow elder electric elegant element elephant elevator
elite else embark embody embrace emerge emotion employ empower empty enable enact end endless
endorse enemy energy enforce engage engine enhance enjoy enlist enough enrich enroll ensure enter
entire entry envelope episode equal equip era erase erode erosion error erupt escape essay essence
estate eternal ethics evidence evil evoke evolve exact example excess exchange excite exclude
excuse execute exercise exhaust exhibit exile exist exit exotic expand expect expire explain
expose express extend extra eye eyebrow fabric face faculty fade faint faith fall false fame
family famous fan fancy fantasy farm fashion fat fatal father fatigue fault favorite feature
february federal fee feed feel female fence festival fetch fever few fiber fiction field figure
file film filter final find fine finger finish fire firm first fiscal fish fit fitness fix flag
flame flash flat flavor flee flight flip float flock floor flower fluid flush fly foam focus fog
foil fold follow food foot force forest forget fork fortune forum forward fossil foster found fox
fragile frame frequent fresh friend fringe frog front frost frown frozen fruit fuel fun funny
furnace fury future gadget gain galaxy gallery game gap garage garbage garden garlic garment gas
gasp gate gather gauge gaze general genius genre gentle genuine gesture ghost giant gift giggle
ginger giraffe girl give glad glance glare glass glide glimpse globe gloom glory glove glow glue
goat goddess gold good goose gorilla gospel gossip govern gown grab grace grain grant grape grass
gravity great green grid grief grit grocery group grow grunt guard guess guide guilt guitar gun
gym habit hair half hammer hamster hand happy harbor hard harsh harvest hat have hawk hazard head
health heart heavy hedgehog height hello helmet help hen hero hidden high hill hint hip hire
history hobby hockey hold hole holiday hollow home honey hood hope horn horror horse hospital host
hotel hour hover hub huge human humble humor hundred hungry hunt hurdle hurry hurt husband hybrid
ice icon idea identify idle ignore ill illegal illness image imitate immense immune impact impose
improve impulse inch include income increase index indicate indoor industry infant inflict inform
inhale inherit initial inject injury inmate inner innocent input inquiry insane insect inside
inspire install intact interest into invest invite involve iron island isolate issue item ivory
jacket jaguar jar jazz jealous jeans jelly jewel job join joke journey joy judge juice jump jungle
junior junk just kangaroo keen keep ketchup key kick kid kidney kind kingdom kiss kit kitchen kite
kitten kiwi knee knife knock know lab label labor ladder lady lake lamp language laptop large
later latin laugh laundry lava law lawn lawsuit layer lazy leader leaf learn leave lecture left
leg legal legend leisure lemon lend length lens leopard lesson letter level liar liberty library
license life lift light like limb limit link lion liquid list little live lizard load loan lobster
local lock logic lonely long loop lottery loud lounge love loyal lucky luggage lumber lunar lunch
luxury lyrics machine mad magic magnet maid mail main major make mammal man manage mandate mango
mansion manual maple marble march margin marine market marriage mask mass master match material
math matrix matter maximum maze meadow mean measure meat mechanic medal media melody melt member
memory mention menu mercy merge merit merry mesh message metal method middle midnight milk million
mimic mind minimum minor minute miracle mirror misery miss mistake mix mixed mixture mobile model
modify mom moment monitor monkey monster month moon moral more morning mosquito mother motion
motor mountain mouse move movie much muffin mule multiply muscle museum mushroom music must mutual
myself mystery myth naive name napkin narrow nasty nation nature near neck need negative neglect
neither nephew nerve nest net network neutral never news next nice night noble noise nominee
noodle normal north nose notable note nothing notice novel now nuclear number nurse nut oak obey
object oblige obscure observe obtain obvious occur ocean october odor off offer office often oil
okay old olive olympic omit once one onion online only open opera opinion oppose option orange
orbit orchard order ordinary organ orient original orphan ostrich other outdoor outer output
outside oval oven over own owner oxygen oyster ozone pact paddle page pair palace palm panda panel
panic panther paper parade parent park parrot party pass patch path patient patrol pattern pause
pave payment peace peanut pear peasant pelican pen penalty pencil people pepper perfect permit
person pet phone photo phrase physical piano picnic picture piece pig pigeon pill pilot pink
pioneer pipe pistol pitch pizza place planet plastic plate play please pledge pluck plug plunge
poem poet point polar pole police pond pony pool popular portion position possible post potato
pottery poverty powder power practice praise predict prefer prepare present pretty prevent price
pride primary print priority prison private prize problem process produce profit program project
promote proof property prosper protect proud provide public pudding pull pulp pulse pumpkin punch
pupil puppy purchase purity purpose purse push put puzzle pyramid quality quantum quarter question
quick quit quiz quote rabbit raccoon race rack radar radio rail rain raise rally ramp ranch random
range rapid rare rate rather raven raw razor ready real reason rebel rebuild recall receive recipe
record recycle reduce reflect reform refuse region regret regular reject relax release relief rely
remain remember remind remove render renew rent reopen repair repeat replace report require rescue
resemble resist resource response result retire retreat return reunion reveal review reward rhythm
rib ribbon rice rich ride ridge rifle right rigid ring riot ripple risk ritual rival river road
roast robot robust rocket romance roof rookie room rose rotate rough round route royal rubber rude
rug rule run runway rural sad saddle sadness safe sail salad salmon salon salt salute same sample
sand satisfy satoshi sauce sausage save say scale scan scare scatter scene scheme school science
scissors scorpion scout scrap screen script scrub sea search season seat second secret section
security seed seek segment select sell seminar senior sense sentence series service session settle
setup seven shadow shaft shallow share shed shell sheriff shield shift shine ship shiver shock
shoe shoot shop short shoulder shove shrimp shrug shuffle shy sibling sick side siege sight sign
silent silk silly silver similar simple since sing siren sister situate six size skate sketch ski
skill skin skirt skull slab slam sleep slender slice slide slight slim slogan slot slow slush
small smart smile smoke smooth snack snake snap sniff snow soap soccer social sock soda soft solar
soldier solid solution solve someone song soon sorry sort soul sound soup source south space spare
spatial spawn speak special speed spell spend sphere spice spider spike spin spirit split spoil
sponsor spoon sport spot spray spread spring spy square squeeze squirrel stable stadium staff
stage stairs stamp stand start state stay steak steel stem step stereo stick still sting stock
stomach stone stool story stove strategy street strike strong struggle student stuff stumble style
subject submit subway success such sudden suffer sugar suggest suit summer sun sunny sunset super
supply supreme sure surface surge surprise surround survey suspect sustain swallow swamp swap
swarm swear sweet swift swim swing switch sword symbol symptom syrup system table tackle tag tail
talent talk tank tape target task taste tattoo taxi teach team tell ten tenant tennis tent term
test text thank that theme then theory there they thing this thought three thrive throw thumb
thunder ticket tide tiger tilt timber time tiny tip tired tissue title toast tobacco today toddler
toe together toilet token tomato tomorrow tone tongue tonight tool tooth top topic topple torch
tornado tortoise toss total tourist toward tower town toy track trade traffic tragic train
transfer trap trash travel tray treat tree trend trial tribe trick trigger trim trip trophy
trouble truck true truly trumpet trust truth try tube tuition tumble tuna tunnel turkey turn
turtle twelve twenty twice twin twist two type typical ugly umbrella unable unaware uncle uncover
under undo unfair unfold unhappy uniform unique unit universe unknown unlock until unusual unveil
update upgrade uphold upon upper upset urban urge usage use used useful useless usual utility
vacant vacuum vague valid valley valve van vanish vapor various vast vault vehicle velvet vendor
venture venue verb verify version very vessel veteran viable vibrant vicious victory video view
village vintage violin virtual virus visa visit visual vital vivid vocal voice void volcano volume
vote voyage wage wagon wait walk wall walnut want warfare warm warrior wash wasp waste water wave
way wealth weapon wear weasel weather web wedding weekend weird welcome west wet whale what wheat
wheel when where whip whisper wide width wife wild will win window wine wing wink winner winter
wire wisdom wise wish witness wolf woman wonder wood wool word work world worry worth wrap wreck
wrestle wrist write wrong yard year yellow you young youth zebra zero zone zoo
";

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use proptest::strategy::ValueTree;
    use proptest::string::string_regex;
    use proptest::test_runner::TestRunner;
    use sha1::{Digest, Sha1};

    use super::*;

    const HEX: &str = "0123456789abcdef";
    const ANY: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    const BIG: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";

    /// Invented characters that look random. No token stands in this file as a whole, so that no
    /// scanner takes it for a leak.
    fn some(alphabet: &str, count: usize) -> String {
        let mut number: u32 = 2_026;
        (0..count)
            .map(|_| {
                number = number.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                char::from(alphabet.as_bytes()[(number >> 16) as usize % alphabet.len()])
            })
            .collect()
    }

    /// Checks many texts at once. `«` and `»` stand around what has to be found.
    fn check<'a>(texts: impl IntoIterator<Item = &'a str>) {
        let mut wrong = Vec::new();
        for marked in texts {
            let text = marked.replace(['«', '»'], "");
            let expected: Vec<&str> = marked
                .split('«')
                .skip(1)
                .map(|part| part.split('»').next().unwrap())
                .collect();
            let hits = find(&text);
            let found: Vec<&str> = hits.iter().map(|hit| &text[hit.start..hit.end]).collect();
            if found != expected {
                wrong.push(format!("{marked:?} gives {found:?}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn tokens_of_services() {
        let any = |count| some(ANY, count);
        let hex = |count| some(HEX, count);
        let big = |count| some(BIG, count);
        let tokens = [
            ("GitHub token", format!("ghp_{}", "a".repeat(36))),
            ("GitHub token", format!("gho_{}", any(36))),
            (
                "GitHub token",
                format!("github_pat_{}_{}", any(22), any(59)),
            ),
            ("GitLab token", format!("glpat-{}", any(20))),
            ("GitLab token", format!("glpat-{}.01.{}", any(40), any(9))),
            (
                "Atlassian token",
                format!("ATATT3xFfGF0{}={}", any(180), big(8)),
            ),
            ("npm token", format!("npm_{}", any(36))),
            ("PyPI token", format!("pypi-AgEIcHlwaS5vcmc{}", any(140))),
            ("RubyGems key", format!("rubygems_{}", hex(48))),
            ("crates.io token", format!("cio{}", any(32))),
            ("Docker token", format!("dckr_pat_{}", any(27))),
            ("AWS key", format!("AKIA{}", big(16))),
            ("AWS key", format!("AKIA{},{}", big(16), any(40))),
            ("AWS key", format!("ASIA{}", big(16))),
            ("Google key", format!("AIzaSy{}", any(33))),
            ("Google key", format!("GOCSPX-{}", any(28))),
            ("Google key", format!("ya29.{}", any(120))),
            ("Azure key", format!("{}8Q~{}", any(3), any(34))),
            ("Azure key", format!("{}JQQJ99{}", any(52), any(26))),
            ("Azure key", format!("{}+ASt{}==", any(76), any(6))),
            ("DigitalOcean token", format!("dop_v1_{}", hex(64))),
            ("Cloudflare token", format!("cfut_{}", any(48))),
            ("Cloudflare token", format!("v1.0-{}-{}", hex(24), hex(146))),
            ("Heroku key", format!("HRKU-{}", any(60))),
            ("Vercel token", format!("vcp_{}", any(56))),
            ("Supabase key", format!("sbp_{}", hex(40))),
            ("HashiCorp token", format!("hvs.{}", any(90))),
            ("Databricks token", format!("dapi{}", hex(32))),
            (
                "Tailscale key",
                format!("tskey-auth-{}-{}", any(17), any(32)),
            ),
            (
                "Anthropic key",
                format!("sk-ant-api03-{}-{}AA", any(80), any(12)),
            ),
            ("OpenAI key", format!("sk-proj-{}", any(150))),
            ("OpenAI key", format!("sk-{}T3BlbkFJ{}", any(20), any(20))),
            ("OpenRouter key", format!("sk-or-v1-{}", hex(64))),
            ("Hugging Face token", format!("hf_{}", any(34))),
            ("Groq key", format!("gsk_{}", any(52))),
            ("xAI key", format!("xai-{}", any(80))),
            ("Perplexity key", format!("pplx-{}", any(48))),
            ("Replicate token", format!("r8_{}", any(37))),
            ("API key", format!("sk-{}", any(48))),
            ("API key", format!("sk-kimi-{}", any(48))),
            (
                "Slack token",
                format!("xoxb-{}-{}-{}", "1".repeat(12), "2".repeat(13), any(24)),
            ),
            (
                "Slack token",
                format!("xapp-1-A{}-{}-{}", big(10), "3".repeat(13), hex(64)),
            ),
            (
                "Discord token",
                format!("MT{}.G{}.{}", any(24), any(5), any(38)),
            ),
            (
                "Telegram bot token",
                format!("{}:AA{}", "123456789", any(33)),
            ),
            ("Twilio key", format!("SK{}", hex(32))),
            ("SendGrid key", format!("SG.{}.{}", any(22), any(43))),
            ("Mailgun key", format!("key-{}", hex(32))),
            ("Mailchimp key", format!("{}-us14", hex(32))),
            ("Brevo key", format!("xkeysib-{}-{}", hex(64), any(16))),
            ("Stripe key", format!("sk_live_{}", any(24))),
            ("Stripe key", format!("rk_test_{}", any(99))),
            ("Stripe key", format!("whsec_{}", any(32))),
            ("Square token", format!("sq0atp-{}", any(22))),
            ("Shopify token", format!("shpat_{}", hex(32))),
            ("Notion key", format!("ntn_{}", any(46))),
            ("Linear key", format!("lin_api_{}", any(40))),
            ("Figma token", format!("figd_{}", any(40))),
            ("Airtable token", format!("pat{}.{}", any(14), hex(64))),
            ("Grafana token", format!("glsa_{}_{}", any(32), hex(8))),
            ("Sentry token", format!("sntryu_{}", hex(64))),
            ("New Relic key", format!("NRAK-{}", big(27))),
            (
                "age key",
                format!(
                    "AGE-SECRET-KEY-1{}",
                    some("023456789ACDEFGHJKLMNPQRSTUVWXYZ", 58)
                ),
            ),
            (
                "age key",
                format!(
                    "AGE-SECRET-KEY-PQ-1{}",
                    some("023456789ACDEFGHJKLMNPQRSTUVWXYZ", 58)
                ),
            ),
            ("recovery key", ["135795"; 8].join("-")),
            (
                "login token",
                format!("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.{}", any(43)),
            ),
            (
                "login token",
                format!("eyJhbGciOiJkaXIifQ..{}.{}.{}", any(16), any(60), any(22)),
            ),
        ];
        for (kind, token) in &tokens {
            for (before, after) in [
                ("", ""),
                ("Use ", " for the server."),
                ("The value is ", "."),
                ("{\"value\": \"", "\"}"),
                ("line\\n", "\\nline"),
                ("(", ")"),
                ("見て：", "。"),
            ] {
                let text = format!("{before}{token}{after}");
                let hit = Hit {
                    kind,
                    start: before.len(),
                    end: before.len() + token.len(),
                };
                assert_eq!(find(&text), [hit], "{text}");
            }
        }
    }

    #[test]
    fn every_form_can_be_found() {
        // The examples are made from the forms themselves. They have many more signs than real
        // tokens, so not every one of them looks random enough.
        let mut runner = TestRunner::deterministic();
        let mut rare = Vec::new();
        for (kind, _, pattern) in FORMATS {
            let examples = string_regex(&format!("(?-u:{})", pattern.replace(r"\b", ""))).unwrap();
            let found = (0..20)
                .map(|_| examples.new_tree(&mut runner).unwrap().current())
                .filter(|example| find(&format!("Use {example} now")).len() == 1)
                .count();
            if found < 5 {
                rare.push(format!("{kind}: {found} of 20 for {pattern}"));
            }
        }
        assert!(rare.is_empty(), "{}", rare.join("\n"));
    }

    #[test]
    fn secrets_with_something_around_them() {
        let any = |count| some(ANY, count);
        let key = any(40);
        let login = "dXNlcjpodW50ZXIy";
        check(
            [
                format!("https://hooks.slack.com/services/«T{}/B{}/{}»", any(8), any(8), any(24)),
                format!("https://discord.com/api/webhooks/1234567890/«{}»", any(68)),
                format!("DefaultEndpointsProtocol=https;AccountName=me;AccountKey=«{}==»;EndpointSuffix=core.windows.net", any(86)),
                format!("https://me.blob.core.windows.net/a?sv=2024-01-01&sig=«{}%3D»&sp=r", any(43)),
                format!("otpauth://totp/Mail:me?secret=«{}»&issuer=Mail", some("ABCDEFGHIJKLMNOPQRSTUVWXYZ234567", 32)),
                format!("Authorization: Bearer «{key}»"),
                format!("Authorization: Bearer «{}»", "a".repeat(40)),
                format!("curl -H 'authorization: token «{key}»' https://api.test"),
                format!("headers: {{\"Authorization\": \"Bearer «{key}»\"}}"),
                format!("Authorization: Basic «{login}»"),
                format!("{{\"auths\": {{\"registry.test\": {{\"auth\": \"«{login}»\"}}}}}}"),
                format!("//registry.test/:_auth=«{login}»"),
                format!("Set-Cookie: «sid={key}; path=/»"),
                format!("aws_secret_access_key = «{key}»"),
                "curl -u me:«hunter2» https://api.test".to_owned(),
                "curl -s https://api.test \\\n  --user \"me:«hunter2»\"".to_owned(),
                "mysql -h db -u root -p«hunter2» shop".to_owned(),
                "sshpass -p «hunter2» ssh me@server".to_owned(),
                "openssl rsa -in a.pem -passin pass:«hunter2»".to_owned(),
                "$p = ConvertTo-SecureString '«hunter2»' -AsPlainText".to_owned(),
                "machine api.test login me password «sunshine»".to_owned(),
            ]
            .iter()
            .map(String::as_str),
        );
    }

    #[test]
    fn private_key_blocks() {
        let line = some(ANY, 64);
        let last = some(ANY, 20);
        for name in ["", "RSA ", "EC ", "OPENSSH ", "ENCRYPTED "] {
            let key = format!(
                "-----BEGIN {name}PRIVATE KEY-----\n{line}\n{line}\n{last}==\n-----END {name}PRIVATE KEY-----"
            );
            let escaped = key.replace('\n', "\\n");
            check([
                format!("My key:\n«{key}»\nThat was it").as_str(),
                format!("{{\"private_key\": \"«{escaped}»\\n\"}}").as_str(),
            ]);
            assert_eq!(redact(&key).0, "[removed: private key]");
        }
        let pgp = format!(
            "-----BEGIN PGP PRIVATE KEY BLOCK-----\nVersion: 1\n\n{line}\n{last}\n=abcd\n-----END PGP PRIVATE KEY BLOCK-----"
        );
        let cut = format!(
            "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-128-CBC,00\n\n{line}\n{line}"
        );
        let code = format!(
            "\"-----BEGIN PRIVATE KEY-----\\n\" +\n  \"{line}\\n\" +\n  \"{last}\\n\" +\n  \"-----END PRIVATE KEY-----\\n\""
        );
        let code = code
            .replacen("-----BEGIN", "«-----BEGIN", 1)
            .replace("KEY-----\\n\"", "KEY-----»\\n\"")
            .replacen("KEY-----»", "KEY-----", 1);
        check([
            format!("«{pgp}»").as_str(),
            format!("«{cut}»").as_str(),
            code.as_str(),
            "if text.contains(\"-----BEGIN PRIVATE KEY-----\") { warn() }",
            "-----BEGIN PRIVATE KEY-----\n<your key here>\n-----END PRIVATE KEY-----",
            "-----BEGIN PRIVATE KEY-----\n...\n-----END PRIVATE KEY-----",
            format!("-----BEGIN PUBLIC KEY-----\n{line}\n-----END PUBLIC KEY-----").as_str(),
            format!("-----BEGIN CERTIFICATE-----\n{line}\n-----END CERTIFICATE-----").as_str(),
        ]);
    }

    #[test]
    fn logins_in_addresses() {
        check([
            "postgres://admin:«s3cret»@db.internal:5432/shop",
            "mongodb+srv://me:«p%40ss-word»@cluster0.abc.mongodb.net/?w=1",
            "redis://:«s3cret»@cache:6379/0",
            "https://me:«s3cret»@git.test/me/project.git",
            "https://me:«a/b?c»@git.test/",
            "postgres://postgres:postgres@localhost:5432/shop",
            "http://localhost:3000/@me",
            "http://a:80,http://me:«s3cret»@b",
            "https://medium.com:443/@name/story",
            "https://github.com/me/project/blob/main/a.rs#L10",
            "https://user:password@example.com/",
            "https://<user>:<password>@host/",
            "https://${USER}:${PASSWORD}@host/",
            "https://user:pass@host/",
            "ssh://git@github.com:22/me/project.git",
        ]);
    }

    #[test]
    fn payment_cards() {
        // The well-known numbers for tests of payment services, in the usual spellings
        let visa = format!("4{}", "1".repeat(15));
        let amex = format!("37828{}10005", "22463");
        let grouped = "4111 1111 1111 1111".to_owned();
        check([
            format!("Card: «{visa}», valid until 12/30").as_str(),
            format!("«{grouped}» 12 30 123").as_str(),
            format!("«{}»", grouped.replace(' ', "-")).as_str(),
            format!("«{grouped}» 2030").as_str(),
            format!("«{amex}»").as_str(),
            // The check digit is wrong
            "4111 1111 1111 1112",
            "4111111111111112",
            // Other long numbers
            "1735689600000000",
            "20261226045003",
            "+49 1512 3456 7890",
            "0.4111111111111111",
            "id-4111111111111111",
            "4111111111111111a",
            // A table of numbers
            "4111 1111 1111 1111 1111 1111 1111",
            format!("1001412661522686,\n{visa},\n1666614000000001").as_str(),
        ]);
    }

    #[test]
    fn phrases_for_recovery() {
        let mut words = RECOVERY_WORDS.split_ascii_whitespace().step_by(83);
        let mut words: Vec<&str> = words.by_ref().take(24).collect();
        words.reverse();
        let twelve = words[..12].join(" ");
        let numbered: Vec<String> = words
            .iter()
            .enumerate()
            .map(|(number, word)| format!("{}. {word}", number + 1))
            .collect();
        let quoted = words[..12].join("\", \"");
        check([
            format!("My recovery phrase: «{twelve}». Keep it.").as_str(),
            format!("«{}»", twelve.to_uppercase()).as_str(),
            format!("«{}»", words.join("\n")).as_str(),
            format!("1. «{}»", numbered.join("\n").trim_start_matches("1. ")).as_str(),
            format!("[\"«{quoted}»\"]").as_str(),
            // Too short, the same word again and again, or the list itself
            words[..11].join(" ").as_str(),
            "true, false, true, true, false, true, false, true, true, false, true, false, true",
            "very long long long long long long long long long long long long long long line",
            RECOVERY_WORDS,
        ]);
    }

    #[test]
    fn list_of_recovery_words_is_the_official_one() {
        let words: Vec<&str> = RECOVERY_WORDS.split_ascii_whitespace().collect();
        let hash: String = Sha1::digest(words.join(" ").as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(words.len(), 2048);
        assert_eq!(hash, "e31aea5364e4b9dec9b8ba127234ea6284630d3a");
    }

    #[test]
    fn passwords_in_settings() {
        check([
            "password = «hunter2hunter2»",
            "DB_PASSWORD=«S3cr3t!pw»\nDB_USER=me",
            "DB_PASSWORD=«sunshine»",
            "export PGPASSWORD='«sunshine»'",
            "MYSQL_PWD=«sunshine»",
            "password: \"«correct horse battery staple»\"",
            "{\"user\": \"me\", \"password\": \"«Tr0ub4dor&3»\"}",
            "{\\\"user\\\": \\\"me\\\", \\\"password\\\": \\\"«hunter2»\\\"}",
            "{\"dbPassword\":\"«hunter2»\",\"port\":5432}",
            "spring.datasource.password=«hunter2»",
            "db_pass: «hunter2»",
            "Server=db;User Id=sa;Password=«Str0ng!Pass»;Encrypt=true",
            "jdbc:mysql://db/shop?user=me&password=«hunter2»&ssl=true",
            "<password>«hunter2»</password>",
            "<add key=\"password\" value=\"«hunter2»\" />",
            "app --user me --password «sunshine» --port 5432",
            "app --password=«sunshine»",
            "requirepass «hunter2»",
            "password: '«it\\'shunter2»'",
            "| password | «hunter2» |",
            "password: 123456 characters",
            "password: «123456»",
            "PASSWORD := b\"«hunter2»\"",
            "let password: &str = \"«hunter2»\";",
            "password => '«hunter2»',",
            "psk=\"«sunshine»\"",
            "client.connect(\"me\", password=\"«sunshine»\")",
            "password = \"«hunter2»",
        ]);
    }

    #[test]
    fn passwords_in_sentences() {
        check([
            "my password is «hunter2»",
            "My password is «sunshine».",
            "My password is «Sunshine!»",
            "The Wi-Fi password is «bluebird»",
            "the wifi password is «bluebird42», the network is called Attic",
            "The password for the admin account is «hunter2».",
            "Password for bob@mail.test on the NAS: «hunter2»",
            "the password that I chose for the router yesterday was «Rosen77»",
            "password hunter2 was refused"
                .replace("hunter2", "«hunter2»")
                .as_str(),
            "Netflix password: «Sunshine»",
            "I changed the password to «hunter2»",
            "password -> «hunter2»",
            "user: bob, password: «hunter2», port: 22",
            "The password is \"«sunshine»\"",
            "The password is `«sunshine»`.",
            "**Password:** «hunter2»",
            "Password:\n«hunter2»",
            "passphrase: «correct horse battery staple»",
            "The passphrase is «correct horse battery staple».",
            "my pin is «4821»",
            "PIN: «4821»",
            "The alarm code is «4821»",
            "CVV: «123»",
            "The gate code is «4821#»",
            "my wifi pass is «hunter2»",
        ]);
    }

    #[test]
    fn passwords_in_many_languages() {
        check([
            "Mein Passwort ist «Sommer».",
            "Das WLAN-Passwort lautet «Blumentopf77»",
            "Kennwort fürs WLAN: «Blumentopf77»",
            "mot de passe : «soleil123»",
            "Mon mot de passe est «soleil123».",
            "La contraseña del correo es «verano2024»",
            "La clave del wifi es «verano2024»",
            "a senha do banco é «praia1987»",
            "la password del router è «estate99»",
            "Het wachtwoord is «zomer123»",
            "hasło do serwera: «lato2024»",
            "heslo je «leto2024»",
            "мой пароль «лето2024»",
            "Пароль от вайфая: «Ромашка77»",
            "şifrem «yaz2024»",
            "Lösenordet är «sommar24»",
            "Adgangskoden er «sommer24»",
            "salasana on «kesa2024»",
            "密码是«abc12345»。",
            "密码：«abc12345»",
            "パスワードは«abc12345»です",
            "비밀번호는 «abc12345»입니다",
            "كلمة المرور هي «abc12345»",
            "הסיסמה היא «abc12345»",
            "รหัสผ่านคือ «abc12345»",
            "पासवर्ड: «abc12345»",
            "mật khẩu là «abc12345»",
            "kata sandi saya: «abc12345»",
        ]);
    }

    #[test]
    fn keys_and_tokens_with_a_name() {
        let key = some(ANY, 32);
        let short = some(ANY, 12);
        check(
            [
                "api_key: «§»",
                "API_KEY=«§»",
                "export STRIPE_KEY=\"«§»\"",
                "{\"apiKey\": \"«§»\"}",
                "x-api-key: «§»",
                "token = \"«§»\"",
                "\"access_token\":\"«§»\"",
                "?access_token=«§»&page=2",
                "client_secret=«§»",
                "secret: «§»",
                "The API key for the weather service is «§».",
                "my api key is «§»",
                "PrivateKey = «§=»",
                "Der API-Schlüssel lautet «§»",
                "API 密钥：«§»",
                "headers.set(\"x-api-key\", \"«§»\")",
                "api_key = \"«¤»\"",
                "JWT_SECRET=mysupersecretvalue",
                "secret: «winterfell»",
            ]
            .map(|text| text.replace('§', &key).replace('¤', &short))
            .iter()
            .map(String::as_str),
        );
    }

    #[test]
    fn harmless_text() {
        check([
            // Facts that a memory is full of
            "The project is built with `cargo build` and tested with `cargo test`.",
            "Never commit to main directly. Open a branch with the name of the task.",
            "The password is stored in 1Password.",
            "Passwords are hashed with argon2id and a salt of 16 bytes.",
            "The API key is in the environment variable WEATHER_API_KEY.",
            "Tokens expire after 3600 seconds, refresh tokens after 30 days.",
            "The password must have at least 12 characters and 1 digit.",
            "The password is expired.",
            "My password is wrong again",
            "I forgot my password yesterday, please reset it",
            "Das Passwort ist abgelaufen.",
            "Passwort: siehe 1Password",
            "Le mot de passe est obligatoire",
            "La contraseña es obligatoria",
            "The secret of good bread is patience",
            "secret: see the handbook, chapter 12",
            "Use max_tokens: 4096 and a context of 200000 tokens.",
            "The primary key is user_id, the foreign key points to orders.id",
            "The key to success is hard work",
            "pass the salt, then pass 2 plates",
            "Tests: pass: 1234, fail: 0",
            "Pass --release to build faster",
            "The compass points north: 0 degrees",
            "GPIO pin: 13",
            "Pinned version: 2024",
            "The exit code is 1234",
            "password manager: Bitwarden, password policy: strict",
            "Passwortlänge: 12",
            "Room 4111, phone +1 555 0100 2030, order 100200300400",
            "The closure you pass to `run_all2` must be fast",
            "The token expires: 2026-12-26T10:00:00Z",
            "The token contract is 0xAb5801a7D398351b8bE11C439e05C5B3259aeC9B",
            "The error code is 4821, the postal code 10115",
            // Placeholders
            "password: <your password>",
            "password = xxxxxxxx",
            "password: ********",
            "password: changeme",
            "password: \"replace-with-your-password\"",
            "DB_PASSWORD=${DB_PASSWORD}",
            "password: ${{ secrets.DB_PASSWORD }}",
            "password: {{ vault_password }}",
            "password = \"%s\"",
            "password=$PASSWORD",
            "password: %PASSWORD%",
            "api_key=<your key>",
            "api_key = \"YOUR_API_KEY\"",
            "api_key: sk-...",
            "OPENAI_API_KEY=sk-xxxxxxxxxxxxxxxxxxxxxxxx",
            "Authorization: Bearer <token>",
            "Authorization: Bearer YOUR_ACCESS_TOKEN_HERE",
            "Authorization: Bearer ${TOKEN}",
            "Authorization: Basic authentication",
            "password: [removed: password]",
            // Code
            "const key = process.env.API_KEY;",
            "password = os.environ[\"DB_PASSWORD\"]",
            "password = getpass.getpass(\"Password: \")",
            "let password = config.password.clone();",
            "if password != confirm_password:",
            "password: str",
            "password: string;",
            "password?: string | null;",
            "password: Option<String>,",
            "password: SecretStr\n    email: EmailStr",
            "Password string `json:\"password\"`",
            "password VARCHAR(255) NOT NULL",
            "password: { type: String, required: true }",
            "password: Joi.string().min(8).required()",
            "password_hash = bcrypt.hash(password, 12)",
            "pub const MAX_PASSWORD: u32 = 1201u32;",
            "pub const IDC_VP_SPIN: u32 = 1006;",
            "token = tokens[i + 1]",
            "let password = pair.0;",
            "let password = entry1\n    .read();",
            "if is_password(text):\n    continue",
            "let private_key: Curve25519Seed<'_> = key",
            "next_token = self.next_token()",
            "\"token_type\": \"bearer\"",
            "secretKeyRef:\n  name: my-app-secrets\n  key: password",
            "password:\n  user1:\n    name: Bob",
            "\"password\": \"Passwort\", \"email\": \"E-Mail\"",
            "\"password\": \"Mot de passe\"",
            "\"password\": \"パスワード\"",
            "<input type=\"password\" name=\"password\" id=\"password\">",
            "PWD=/home/me/project",
            "OLDPWD=/home/me",
            "secret: /run/secrets/db",
            "key: ~/.ssh/id_ed25519",
            "tls_private_key: ./certs/server-2024.key",
            // Long values that are no secrets
            "commit 3f786850e387550fdab836ed7e6dc881de23001b",
            "See 3f78685 and 9d1dcfd",
            "id: 123e4567-e89b-12d3-a456-426614174000",
            "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "integrity sha512-z4PhNX7vuL3xVChQ1m2AB9Yg5AULVxXcg/SpIdNs6c5H0NE8XYXysP+DGNKHfuwvY7kxvUdBeoGlODJ6+SfaPg==",
            "md5: d41d8cd98f00b204e9800998ecf8427e",
            "C:\\Users\\me\\AppData\\Local\\Programs\\tool\\bin\\tool.exe",
            "/usr/lib/x86_64-linux-gnu/libssl.so.3",
            "https://example.org/a/b/c?utm_source=mail&utm_medium=x#section-2",
            "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk",
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGPqmXY6oJXmYv0oVJ3l6s1sUu5m0q3rj0dG8d2xgkO4 me@pc",
            "class=\"sk-folding-cube sk-animation-delay-element\"",
            "task-list-item-with-a-long-name-in-kebab-case",
        ]);
    }

    #[test]
    fn long_values_are_removed_as_a_whole() {
        let token = some(ANY, 6000);
        check([
            format!("access_token: \"«{token}»\"").as_str(),
            format!("access_token={token}&a=b")
                .replace(&token, &format!("«{token}»"))
                .as_str(),
            format!("password=(a,b) api_key=«{token}»").as_str(),
        ]);
        // Nothing gets slow, and nothing is found where nothing is.
        assert_eq!(find(&"pwd=(".repeat(20_000)), []);
    }

    #[test]
    fn redacted_text_keeps_the_rest() {
        let token = format!("ghp_{}", some(ANY, 36));
        let (text, kinds) = redact(&format!(
            "Größe 😀: password = hunter2hunter2, token {token}. Ende"
        ));
        assert_eq!(
            text,
            "Größe 😀: password = [removed: password], token [removed: GitHub token]. Ende"
        );
        assert_eq!(kinds, ["password", "GitHub token"]);
        assert_eq!(redact(&text), (text.clone(), Vec::new()));
        assert_eq!(redact(""), (String::new(), Vec::new()));
        // The form of a token says more than the name in front of it.
        assert_eq!(redact(&format!("password={token}")).1, ["GitHub token"]);
    }

    proptest! {
        #[test]
        fn any_text_is_fine(text in "(?s).{0,300}") {
            check_hits(&text);
        }

        #[test]
        fn any_mix_of_hints_is_fine(
            parts in proptest::collection::vec(
                prop_oneof![
                    Just("password".to_owned()),
                    Just("PIN ".to_owned()),
                    Just("API_KEY".to_owned()),
                    Just("пароль".to_owned()),
                    Just("密码是".to_owned()),
                    Just("-----BEGIN PRIVATE KEY-----".to_owned()),
                    Just("://a:b@".to_owned()),
                    Just("4111 1111 1111 1111".to_owned()),
                    Just("zoo wrong ".repeat(3)),
                    "[=:\"'` \\\\\n.,;&<>*|(){}$-]{1,4}",
                    "[a-zA-Z0-9+/=_-]{1,90}",
                    "\\PC{1,5}",
                ],
                0..20,
            )
        ) {
            check_hits(&parts.concat());
        }
    }

    /// Hits are in order, not empty, without overlaps and at the borders of characters.
    fn check_hits(text: &str) {
        let mut done = 0;
        for hit in find(text) {
            assert!(done <= hit.start && hit.start < hit.end, "{text:?}");
            assert!(text.get(hit.start..hit.end).is_some(), "{text:?}");
            done = hit.end;
        }
        let (clean, kinds) = redact(text);
        assert_eq!(kinds.is_empty(), clean == text);
    }
}
