use super::process::ok;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;
use std::process::Command;

fn check_path(run: &Command, path: impl AsRef<Path>, expected: &[u8]) {
    let mut cmd = Command::new(run.get_program());
    cmd.args(run.get_args())
        .current_dir(run.get_current_dir().unwrap())
        .arg(path.as_ref());
    assert_eq!(ok(&mut cmd), expected, "{cmd:?}");
}

pub fn check_private_file(hosted: impl FnOnce(&Path, &str) -> Vec<Command>) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("store")).unwrap();
    symlink("store", root.join("alias")).unwrap();
    symlink("store/data", root.join("link")).unwrap();
    fs::write(root.join("store/data"), [255, 0, 42]).unwrap();
    fs::write(root.join("empty"), []).unwrap();
    fs::set_permissions(root.join("empty"), fs::Permissions::from_mode(0o600)).unwrap();
    let source = r#"
        fn main()->i64 {
            let mut path=env::arg(0);
            let mut out=vec::new(u8);
            vec::push(&mut out,u8(7));
            let accepted=fs::read_private(&path,&mut out);
            if accepted {
                if vec::len(&out)==0 { return 0; }
                assert vec::len(&out)==3 && vec::get(&out,0)==u8(255);
                assert vec::get(&out,1)==u8(0);
                vec::push(&mut path,u8(0));
                assert !fs::read_private(&path,&mut out);
                return i64(vec::pop(&mut out));
            }
            assert vec::len(&out)==1 && vec::get(&out,0)==u8(7);
            if fs::read(&path,&mut out) { return 1; }
            return -1;
        }"#;
    for run in hosted(root, source) {
        let file = root.join("store/data");
        for mode in [0o644, 0o660, 0o602, 0o400] {
            fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
            check_path(
                &run,
                "store/data",
                if mode & 0o022 == 0 { b"42\n" } else { b"1\n" },
            );
        }
        check_path(&run, "empty", b"0\n");
        for bad in [
            "store",
            "missing",
            "alias/data",
            "alias/../store/data",
            "link",
            "",
        ] {
            check_path(&run, bad, b"-1\n");
        }
        let hard = root.join("hard");
        fs::hard_link(&file, &hard).unwrap();
        check_path(&run, "hard", b"1\n");
        check_path(&run, "store/data", b"1\n");
        fs::remove_file(hard).unwrap();
        check_path(&run, "store/data", b"42\n");
        let shell = fs::canonicalize("/bin/sh").unwrap();
        if shell.metadata().unwrap().uid() != rustix::process::geteuid().as_raw() {
            check_path(&run, &shell, b"1\n");
        }
    }
}

pub fn check_private_dir(hosted: impl FnOnce(&Path, &str) -> Vec<Command>) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir_all(dir.join("real/sub")).unwrap();
    fs::set_permissions(dir.join("real/sub"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(dir.join("file"), b"").unwrap();
    symlink("real", dir.join("alias")).unwrap();
    let source = r#"
        fn main()->i64 {
            let mut path=env::arg(0);
            let mut n=0;
            if fs::private_dir(&path) { n=42; }
            vec::push(&mut path,u8(0));
            assert !fs::private_dir(&path);
            return n;
        }"#;
    for run in hosted(dir, source) {
        check_path(&run, "real/sub", b"42\n");
        for name in [
            "alias",
            "alias/sub",
            "alias/../real/sub",
            "file",
            "missing",
            "",
        ] {
            check_path(&run, name, b"0\n");
        }
        if fs::metadata("/").unwrap().uid() != rustix::process::geteuid().as_raw() {
            check_path(&run, "/", b"0\n");
        }
        for mode in [0o770, 0o702, 0, 0o755] {
            fs::set_permissions(dir.join("real/sub"), fs::Permissions::from_mode(mode)).unwrap();
            check_path(
                &run,
                "real/sub",
                if mode & 0o022 == 0 { b"42\n" } else { b"0\n" },
            );
        }
    }
}

pub fn check_self_image(hosted: impl FnOnce(&Path, &str) -> Vec<Command>) {
    let temp = tempfile::tempdir().unwrap();
    let source = r#"
        fn main() {
            let copy=env::arg(0);
            let link=env::arg(1);
            let mut bytes=vec::new(u8);
            vec::push(&mut bytes,u8(42));
            assert !fs::read(&link,&mut bytes);
            assert process::image(&mut bytes);
            assert vec::get(&bytes,0)==u8(127);
            assert fs::create(&copy,&bytes,false);
            return;
        }
    "#;
    let copy = temp.path().join("copy");
    for mut run in hosted(temp.path(), source) {
        assert_eq!(ok(run.arg(&copy).arg("/proc/self/exe")), b"");
        assert!(fs::read(&copy).unwrap() == fs::read(run.get_program()).unwrap());
        fs::remove_file(&copy).unwrap();
    }
}

pub fn check_variable(hosted: impl FnOnce(&Path, &str) -> Vec<Command>) {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let temp = tempfile::tempdir().unwrap();
    let source = r#"
        fn main()->i64 {
            let name=env::arg(0);
            let empty=env::arg(1);
            let mut value=vec::new(u8);
            assert env::var(&name,&mut value);
            assert vec::len(&value)==8193;
            assert vec::get(&value,0)==u8(255);
            assert vec::get(&value,8192)==u8(61);
            vec::set(&mut value,0,u8(42));
            let mut invalid=vec::new(u8);
            assert !env::var(&invalid,&mut value);
            vec::push(&mut invalid,u8(65));
            assert !env::var(&invalid,&mut value);
            vec::push(&mut invalid,u8(61));
            assert !env::var(&invalid,&mut value);
            vec::push(&mut invalid,u8(0));
            assert !env::var(&invalid,&mut value);
            assert vec::len(&value)==8193 && vec::get(&value,0)==u8(42);
            assert env::var(&name,&mut value);
            assert vec::get(&value,0)==u8(255);
            let mut terminated=env::arg(0);
            vec::push(&mut terminated,u8(0));
            assert !env::var(&terminated,&mut value);
            assert env::var(&empty,&mut value);
            assert vec::len(&value)==0;
            assert !env::var(&value,&mut terminated);
            return vec::len(&value);
        }
    "#;
    let key = OsStr::from_bytes(b"A\xfe");
    let mut raw = vec![b'='; 8193];
    raw[0] = 255;
    for mut cmd in hosted(temp.path(), source) {
        cmd.env_clear()
            .env("AB", "prefix")
            .env("C", "")
            .env(key, OsStr::from_bytes(&raw))
            .arg(key)
            .arg("C");
        assert_eq!(ok(&mut cmd), b"0\n");
    }
}
