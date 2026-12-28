//! The computer's records of paired phones and the addresses of a pairing code.

use std::fs;
use std::net::IpAddr;
use std::path::PathBuf;

use client_mcp::link::{Identity, PairedPhone};
use client_mcp::phones::{local_addresses, shown_name, Phones};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("anixops-mcp-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn phone(name: &str) -> PairedPhone {
    PairedPhone {
        name: name.to_string(),
        fingerprint: Identity::generate().unwrap().fingerprint(),
        addresses: vec!["192.168.1.20:40000".parse().unwrap()],
    }
}

#[test]
fn phones_are_kept_by_name_for_this_user_only() {
    let dir = scratch("phones");
    let mut phones = Phones::open(&dir).unwrap();
    assert!(phones.list().is_empty());
    let identity = phones.identity().unwrap();
    let first = phone("Pixel");
    let second = phone("Pixel");
    assert_eq!(phones.add(&first).unwrap(), "Pixel");
    assert_eq!(phones.add(&second).unwrap(), "Pixel 2");
    // Paired again: the same record, not one more.
    assert_eq!(phones.add(&first).unwrap(), "Pixel");

    let mut reopened = Phones::open(&dir).unwrap();
    assert!(reopened.identity().unwrap() == identity);
    assert_eq!(reopened.list().len(), 2);
    assert_eq!(reopened.get("Pixel"), Some(first));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [dir.clone(), dir.join("phones.json")] {
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "{}", path.display());
        }
    }
    assert!(reopened.remove("Pixel").unwrap());
    assert!(!reopened.remove("Pixel").unwrap());
    assert_eq!(Phones::open(&dir).unwrap().list().len(), 1);

    // A file that cannot be read is an error, not an empty list that would be written over it.
    fs::write(dir.join("phones.json"), b"not json").unwrap();
    assert!(Phones::open(&dir).is_err());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_code_names_local_addresses_only_and_names_are_printable() {
    let mesh: IpAddr = "100.64.0.9".parse().unwrap();
    let addresses = local_addresses(&[mesh, mesh]).unwrap();
    assert_eq!(addresses[0], mesh);
    assert_eq!(addresses.iter().filter(|a| **a == mesh).count(), 1);
    assert!(addresses.len() <= 8);
    assert!(local_addresses(&["203.0.113.5".parse().unwrap()]).is_err());
    assert_eq!(shown_name("a\u{1b}[2J\nb"), "a_2Jb");
    assert_eq!(shown_name(" \n"), "phone");
    // Safe inside the quotes of the command the user copies; letters of any script stay.
    assert_eq!(
        shown_name("小明的手机 -_.\"$`\\!;|'"),
        "小明的手机 -_.________"
    );
    // Direction controls and zero-width characters are dropped.
    assert_eq!(
        shown_name("a\u{202e}b\u{200b}\u{2066}c\u{feff}\u{3164}"),
        "abc"
    );
}

#[test]
fn saving_keeps_what_another_run_saved_and_stops_when_the_identity_changed() {
    let dir = scratch("phones-shared");
    let mut first = Phones::open(&dir).unwrap();
    first.identity().unwrap();
    let mut second = Phones::open(&dir).unwrap();
    second.add(&phone("tablet")).unwrap();
    // `first` read the file before the tablet was saved, as a `pair` that waited does.
    first.add(&phone("Pixel")).unwrap();
    assert_eq!(Phones::open(&dir).unwrap().list().len(), 2);
    assert!(second.remove("Pixel").unwrap());
    first.add(&phone("watch")).unwrap();
    let names: Vec<String> = Phones::open(&dir)
        .unwrap()
        .list()
        .into_iter()
        .map(|phone| phone.name)
        .collect();
    assert_eq!(names, ["tablet", "watch"]);

    fs::remove_file(dir.join("phones.json")).unwrap();
    Phones::open(&dir).unwrap().identity().unwrap();
    assert!(first.add(&phone("Pixel")).is_err());
    assert!(Phones::open(&dir).unwrap().list().is_empty());
    let _ = fs::remove_dir_all(dir);
}
