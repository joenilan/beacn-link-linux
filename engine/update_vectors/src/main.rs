//! update-vectors SEED COUNT DIRECTORY: writes `cases` and the Rust `expected`.
#![allow(dead_code)]
include!(concat!(env!("OUT_DIR"), "/updates.rs"));

use std::io::Write;

struct Dice(u64);
impl Dice {
    fn n(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545F4914F6CDD1D) >> 33) as usize % below
    }
    fn one<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.n(of.len())]
    }
    fn rare(&mut self) -> bool {
        self.n(12) == 0
    }
}
const NUMBERS: [&str; 14] = ["0", "1", "2", "3", "9", "10", "11", "01", "00", "", "18446744073709551615", "18446744073709551616", "x", "-1"];
const WORDS: [&str; 16] = ["beta", "alpha", "rc", "1", "2", "10", "02", "0", "beta-2", "B", "", "é", "99999999999999999999999", "99999999999999999999998", "a_b", "-"];

fn version(d: &mut Dice) -> String {
    let small = |d: &mut Dice| if d.rare() { d.one(&NUMBERS).to_owned() } else { d.n(4).to_string() };
    let mut v = format!("{}.{}.{}", if d.n(3) > 0 { "0".into() } else { small(d) }, small(d), small(d));
    if d.rare() {
        v.push_str(d.one(&[".0", ".", " ", "-", "+", "-+"]));
    }
    for (mark, often) in [("-", 2), ("+", 8)] {
        if d.n(often) == 0 {
            v.push_str(mark);
            let words: Vec<&str> = (0..1 + d.n(3)).map(|_| if d.n(3) > 0 { d.one(&WORDS[..6]) } else { d.one(&WORDS) }).collect();
            v.push_str(&words.join("."));
        }
    }
    if d.n(60) == 0 {
        v = format!("1.0.0-{}", "a".repeat(118 + d.n(8)));
    }
    v
}
fn package(d: &mut Dice, v: &str) -> String {
    let other = version(d);
    let v = if d.rare() { &other } else { v };
    let n = d.one(&["1", "1", "1", "12", "1234", "12345", "", "a", "1.1", "٣"]);
    let f = d.one(&["44", "44", "44", "45", "1234", "", "4x", "44.fc43"]);
    match d.n(9) {
        0 | 1 => format!("linx-{v}-{n}.fc{f}.x86_64.rpm"),
        2 | 3 => format!("linx_{v}-{n}_amd64.deb"),
        4 | 5 => format!("linx-{v}-x86_64-linux.tar.gz"),
        6 => d.one(&["SHA256SUMS", "sha256sums", "linx", "../linx", "LINX-0.1.1-x86_64-linux.tar.gz", ""]).into(),
        7 => format!("linx-{v}-{n}.fc{f}.aarch64.rpm"),
        _ => format!("linx-{v}-x86_64-linux.tar.gz{}", d.one(&["", ".sig", " ", "/"])),
    }
}
fn release(d: &mut Dice) -> Value {
    let v = version(d);
    let mut assets: Vec<Value> = (0..d.n(6))
        .map(|_| {
            let size = match d.n(10) {
                0 => serde_json::json!(0),
                1 => serde_json::json!(MAX_PACKAGE_BYTES + d.n(3) as u64 - 1),
                2 => serde_json::json!(["5", "x"][d.n(2)]),
                3 => serde_json::json!(-5),
                4 => serde_json::json!(5.5),
                _ => serde_json::json!(1 + d.n(90_000_000)),
            };
            let mut a = serde_json::json!({"name": package(d, &v), "size": size, "browser_download_url": "https://example.org/x"});
            if d.rare() {
                a.as_object_mut().unwrap().remove(["name", "size"][d.n(2)]);
            }
            if d.n(40) == 0 { Value::Null } else { a }
        })
        .collect();
    if d.n(5) > 0 {
        let at = d.n(assets.len() + 1);
        assets.insert(at, serde_json::json!({"name": SUMS_NAME, "size": 300}));
    }
    let mut r = serde_json::json!({"tag_name": format!("{}{v}", if d.rare() { d.one(&["", "V", "vv", "release-", " v"]) } else { "v" }),
        "draft": d.n(8) == 0, "prerelease": true, "body": "Notes \"ä\"\n- ✓ one \\ two", "assets": assets, "author": {"id": 1.5e3, "x": [null, true]}});
    if d.rare() {
        let key = ["tag_name", "draft", "assets"][d.n(3)];
        if d.n(2) == 0 {
            r.as_object_mut().unwrap().remove(key);
        } else {
            r[key] = [Value::Null, serde_json::json!("x"), serde_json::json!(3), serde_json::json!({})][d.n(4)].clone();
        }
    }
    r
}
fn feed(d: &mut Dice) -> Vec<u8> {
    let list = Value::Array((0..d.n(7)).map(|_| release(d)).collect());
    let mut text = match d.n(30) {
        0 => serde_json::json!({"message": "x"}).to_string(),
        1 => serde_json::to_string_pretty(&list).unwrap(),
        _ => list.to_string(),
    }
    .into_bytes();
    if d.rare() && !text.is_empty() {
        for _ in 0..1 + d.n(2) {
            let at = d.n(text.len());
            match d.n(3) {
                0 => text.truncate(at.max(1)),
                1 => text[at] = [b'"', b',', b'}', b'0', 0xff, b' ', 0][d.n(7)],
                _ => text.insert(at, [b'[', b'{', b'\\', b'1', b'\n'][d.n(5)]),
            }
        }
    }
    text
}
fn sums(d: &mut Dice, name: &str) -> String {
    let mut text = String::new();
    for _ in 0..d.n(6) {
        let digit = d.one(&["a", "a", "a", "b", "0", "A", "g"]);
        let hash = digit.repeat(if d.rare() { 62 + d.n(4) } else { 64 });
        let other = package(d, "0.2.0");
        text += &format!("{hash}{}{}{}", if d.rare() { d.one(&[" ", " *", "   ", "\t"]) } else { "  " }, if d.n(3) > 0 { name } else { &other }, d.one(&["\n", "\n", "\n", "\r\n", ""]));
    }
    text
}
fn address(d: &mut Dice) -> String {
    let host = d.one(&["github.com", "api.github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com", "github.com.evil.org",
        "evil.org", "evilgithub.com", "raw.githubusercontent.com", "github.com@evil.org", "evil.org/github.com", "evil.org?github.com", "evil.org#github.com", "user:pass@github.com", "x@github.com", "127.0.0.1"]);
    format!("{}{host}{}{}", if d.rare() { d.one(&["http://", "ftp://", "file://"]) } else { "https://" },
        if d.n(4) == 0 { d.one(&[":443", ":80", ":444", ":8443"]) } else { "" }, d.one(&["/a/b", "/", "", "/x?y=https://evil.org", "/@evil.org", "?x", "#x"]))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut d = Dice(args[1].parse::<u64>().unwrap().wrapping_mul(0x9E3779B97F4A7C15) | 1);
    let text = |b: &[u8]| hex(b);
    let mut cases = std::io::BufWriter::new(File::create(format!("{}/cases", args[3])).unwrap());
    let mut expected = std::io::BufWriter::new(File::create(format!("{}/expected", args[3])).unwrap());
    let kinds = [InstallKind::Rpm, InstallKind::Deb, InstallKind::Tarball, InstallKind::Unmanaged];
    let (mut offered, mut packaged, mut summed, mut followed) = (0, 0, 0, 0);
    for _ in 0..args[2].parse::<usize>().unwrap() {
        let (case, answer) = match d.n(10) {
            0..6 => {
                let (kind, current, body) = (d.n(4), if d.rare() { version(&mut d) } else { CURRENT_VERSION.into() }, feed(&mut d));
                let answer = match parse_releases(&body, kinds[kind], &current) {
                    Err(why) => format!("! {why}"),
                    Ok(None) => "-".into(),
                    Ok(Some(c)) => {
                        offered += 1;
                        packaged += c.package.is_some() as u32;
                        format!("{} {}", text(c.version.as_bytes()), c.package.map_or("-".into(), |p| format!("{} {}", text(p.name.as_bytes()), p.size)))
                    }
                };
                (format!("feed\t{kind}\t{}\t{}", text(current.as_bytes()), text(&body)), answer)
            }
            6 | 7 => {
                let name = package(&mut d, "0.2.0");
                let list = sums(&mut d, &name);
                let got = parse_sums(&list, &name);
                summed += got.is_some() as u32;
                (format!("sums\t{}\t{}", text(list.as_bytes()), text(name.as_bytes())), got.unwrap_or("-".into()))
            }
            8 => {
                let url = address(&mut d);
                let good = reqwest::Url::parse(&url).is_ok_and(|u| redirect_allowed(&u, 1));
                followed += good as u32;
                (format!("hop\t{}", text(url.as_bytes())), u8::from(good).to_string())
            }
            _ => {
                let tag = match d.n(5) {
                    0 => "\"".repeat(254 + d.n(5)),
                    _ => format!("{}\"{}\"{}", d.one(&["W/", "", "é", "\r\nX: y"]), d.n(99999), d.one(&["", "", "\u{7f}", "\t"])),
                };
                (format!("tag\t{}", text(tag.as_bytes())), u8::from(safe_validator(Some(tag)).is_some()).to_string())
            }
        };
        writeln!(cases, "{case}").unwrap();
        writeln!(expected, "{answer}").unwrap();
    }
    eprintln!("{offered} newer releases, {packaged} with a package, {summed} checksums and {followed} redirects accepted");
}
