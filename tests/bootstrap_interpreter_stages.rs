#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

#[path = "bootstrap_interpreter/pack.rs"]
mod pack;
use pack::packed;
#[path = "bootstrap_project/fixture.rs"]
mod fixture;
#[path = "bootstrap_project/stages.rs"]
mod stages;

fn with_path(path: &std::path::Path) -> String {
    let mut source = "fn main()->i64 {let mut path=vec::new(u8);".to_string();
    for byte in path.as_os_str().as_encoded_bytes() {
        source.push_str(&format!("vec::push(&mut path,u8({byte}));"));
    }
    source
}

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
    std::fs::set_permissions(
        root.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let mut lock = with_path(root.path());
    lock.push_str("assert fs::private_dir(&path);assert fs::lock(&path,true);assert !fs::lock(&path,false);assert fs::unlock();assert !fs::unlock();assert fs::lock(&path,false);return 42;}");
    let mut cases: Vec<(&[u8], i32, &[u8])> = vec![
        (lock.as_bytes(), 0, b"42\n"),
        (br#"fn main()->i64 {
            let mut command=vec::new(u8);
            let args="/bin/cat\0\0";
            let mut i=0;
            while i<text::len(args) {vec::push(&mut command,u8(text::byte(args,i)));i=i+1;}
            let mut data=vec::new(u8);
            vec::push(&mut data,u8(1));
            while vec::len(&data)<8 {vec::push(&mut data,u8(0));}
            vec::push(&mut data,u8(42));
            let mut output=vec::new(u8);
            assert process::run_files(&command,&data,&mut output)==0;
            return i64(vec::pop(&mut output));
        }"#,0,b"42\n"),
        (b"fn main()->i64 {
            let mut data=vec::new(u8);
            vec::push(&mut data,u8(42));
            if process::image(&mut data) {
                assert vec::len(&data)>64 && vec::get(&data,0)==u8(127);
                return 42;
            }
            assert vec::len(&data)==1;
            return i64(vec::get(&data,0));
        }",0,b"42\n"),
        (br#"fn main()->i64 {
            let mut key=vec::new(u8);
            let mut i=0;
            while i<4 {vec::push(&mut key,u8(text::byte("PATH",i)));i=i+1;}
            let mut value=vec::new(u8);
            assert env::var(&key,&mut value);
            vec::push(&mut key,u8(0));
            assert !env::var(&key,&mut value);
            assert vec::len(&value)==12;
            return i64(vec::get(&value,0));
        }"#,0,b"47\n"),
        (include_bytes!("../examples/integers.xeno"),0,b"42\n"),
        (&bundle,0,b"42\n"),
        (b"fn main()->i64 {let mut path=vec::new(u8);assert fs::cwd(&mut path);assert vec::len(&path)>0;return env::count();}",0,b"0\n"),
        (b"fn move(v:Vec<u8>)->Vec<u8>{return v;} fn main()->i64 {let mut v=vec::new(u8);vec::push(&mut v,u8(42));v=move(v);return i64(vec::pop(&mut v));}",0,b"42\n"),
        (br#"fn main(){io::print("A\0");io::write(255);io::println(io::read());return;}"#,0,b"A\0\xff-1\n"),
        (r#"fn main()->i64{let s="1234567β\0";io::print(s);return text::byte(s,7);}"#.as_bytes(),0,b"1234567\xce\xb2\x00206\n"),
        (b"fn main()->i64 {return math::clamp(46, 0, 42);}",0,b"42\n"),
        (b"fn main()->i64 {let n=u64(0xffffffffffffffff); return i64(n / u64(0x600000000000000));}",0,b"42\n"),
        (overflow.as_bytes(),1,error.as_bytes()),
    ];
    let large = root.path().join("large");
    let data: Vec<_> = (0..=255_u8).cycle().take(262144).collect();
    std::fs::write(&large, data).unwrap();
    let mut read = with_path(&large);
    read.push_str(
        "let mut v=vec::new(u8);vec::push(&mut v,u8(42));
         assert fs::read(&path,&mut v);
         assert vec::len(&v)==262144 && vec::get(&v,0)==u8(0);
         assert bytes::load_u16_le(&v[262142..])==u16(0xfffe);
         return i64(vec::pop(&mut v));}",
    );
    cases.push((read.as_bytes(), 0, b"255\n"));
    let file = root.path().join("bytes");
    std::fs::write(&file, b"\xff").unwrap();
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let mut replace = with_path(&file);
    replace.push_str(
        "let mut old=vec::new(u8);assert fs::read_private(&path,&mut old);assert vec::get(&old,0)==u8(255);let next=vec::new(u8);
        assert !fs::replace(&path,&next,&next);assert fs::replace(&path,&old,&next);
        assert !fs::replace(&path,&old,&next);assert fs::replace(&path,&next,&old);
        assert fs::publish(&path,&next,true);assert fs::publish(&path,&old,false);
        assert fs::same_file(&path,&path);return 42;}",
    );
    cases.push((replace.as_bytes(), 0, b"42\n"));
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
    assert_eq!(std::fs::read(file).unwrap(), b"\xff");
    std::fs::File::open(root.path())
        .unwrap()
        .try_lock()
        .unwrap();
}
