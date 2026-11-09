//! Random nicknames for ships, two names joined with a dash, like "Agnes-Molly"

const NAMES: [&str; 11] = [
    "Agnes",
    "Kajsa",
    "Signe",
    "Cassandra",
    "Laura",
    "Molly",
    "Tilda",
    "Selina",
    "Amanda",
    "Hanna",
    "Elaine"
];

/// Two different names from NAMES, joined with a dash
pub(crate) fn generate_nickname() -> String {
    let first = fastrand::usize(..NAMES.len());
    // One of the others: picked from one fewer, and skipping past the first
    let mut second = fastrand::usize(..NAMES.len() - 1);
    if second >= first {
        second += 1;
    }
    format!("{}-{}", NAMES[first], NAMES[second])
}
