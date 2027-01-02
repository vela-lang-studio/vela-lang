#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

#[path = "bootstrap_interpreter/pack.rs"]
mod pack;
use pack::packed;
#[path = "bootstrap_project/fixture.rs"]
mod fixture;
#[path = "bootstrap_project/stages.rs"]
mod stages;

#[test]
fn both_second_generations_execute_checked_bytecode_without_external_tools() {
    let overflow = "fn main()->i64 {return 9223372036854775807+1;}";
    let error = format!(
        "\n#error byte {} integer overflow\n",
        overflow.find('+').unwrap()
    );
    let loader = format!(
        "{}\n{}{}",
        fixture::project_source(),
        include_str!("bootstrap_project/files.xeno"),
        include_str!("bootstrap_project/bundle.xeno")
    );
    let (input, expected) = fixture::offline();
    let bundle = fixture::run(&loader, &input).unwrap();
    assert_eq!(bundle, expected);
    let root = tempfile::tempdir().unwrap();
    let mut lock = "fn main()->i64 {let mut path=vec::new(u8);".to_string();
    for byte in root.path().as_os_str().as_encoded_bytes() {
        lock.push_str(&format!("vec::push(&mut path,u8({byte}));"));
    }
    lock.push_str("assert fs::lock(&path,true);assert !fs::lock(&path,false);assert fs::unlock();assert !fs::unlock();assert fs::lock(&path,false);return 42;}");
    let mut cases: Vec<(&[u8], i32, &[u8])> = vec![
        (lock.as_bytes(), 0, b"42\n"),
        (include_bytes!("../examples/integers.xeno"),0,b"42\n"),
        (&bundle,0,b"42\n"),
        (b"fn main()->i64 {let mut path=vec::new(u8);assert fs::cwd(&mut path);assert vec::len(&path)>0;return env::count();}",0,b"0\n"),
        (b"fn move(v:Vec<u8>)->Vec<u8>{return v;} fn main()->i64 {let mut v=vec::new(u8);vec::push(&mut v,u8(42));v=move(v);return i64(vec::pop(&mut v));}",0,b"42\n"),
        (br#"fn main(){io::print("A\0");io::write(255);io::println(io::read());return;}"#,0,b"A\0\xff-1\n"),
        (b"fn main()->i64 {return math::clamp(46, 0, 42);}",0,b"42\n"),
        (b"fn main()->i64 {let n=u64(0xffffffffffffffff); return i64(n / u64(0x600000000000000));}",0,b"42\n"),
        (overflow.as_bytes(),1,error.as_bytes()),
    ];
    let mut examples: Vec<_> = std::fs::read_dir("examples/verified")
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "xeno"))
        .collect();
    examples.sort();
    assert!(!examples.is_empty());
    let programs: Vec<_> = examples
        .iter()
        .map(|path| {
            let source = std::fs::read_to_string(path).unwrap();
            let mut expected = Vec::new();
            xeno::compile(&source)
                .unwrap()
                .run(&mut &b""[..], &mut expected)
                .unwrap();
            (source, expected)
        })
        .collect();
    for (source, expected) in &programs {
        cases.push((source.as_bytes(), 0, expected));
    }
    stages::generations(&packed(), &cases);
    std::fs::File::open(root.path())
        .unwrap()
        .try_lock()
        .unwrap();
}
