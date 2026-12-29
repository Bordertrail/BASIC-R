//! Foundation caches Locale.current. Run each case in its own temporary home.
use objc2_foundation::NSLocale;
use std::process::Command;
use workbench_services::collation::Needle;

fn main() {
    if let Some(region) = std::env::args()
        .nth(1)
        .filter(|s| s == "-AppleLocale")
        .and_then(|_| std::env::args().nth(2))
    {
        let actual = NSLocale::currentLocale().localeIdentifier().to_string();
        println!("locale={actual}");
        assert!(actual.starts_with(&region));
        let (input, query, negative) = match region.as_str() {
            "tr_TR" => ("feature/İSTANBUL", "istanbul", "ıstanbul"),
            "de_DE" => ("fix/ÜBER", "u\u{308}ber", "uber"),
            "ja_JP" => ("タグ/ガイド", "カ\u{3099}イド", "カイド"),
            "ko_KR" => ("수정/한글", "한글", "한국"),
            "zh_CN" => ("修复/项目🙂", "项目🙂", "项目😃"),
            _ => unreachable!(),
        };
        assert!(Needle::new(query).matches(input));
        assert!(!Needle::new(negative).matches(input));
        return;
    }
    for region in ["tr_TR", "de_DE", "ja_JP", "ko_KR", "zh_CN"] {
        let home = tempfile::tempdir().unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .env("CFFIXED_USER_HOME", home.path())
            .env("HOME", home.path())
            .args([
                "-AppleLocale",
                region,
                "-AppleLanguages",
                &format!("({})", &region[..2]),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "failed locale {region}");
    }
}
