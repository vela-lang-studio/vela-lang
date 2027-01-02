#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

#[path = "bootstrap_interpreter/pack.rs"]
mod pack;
use pack::packed;
#[path = "bootstrap_project/stages.rs"]
mod stages;

#[test]
fn both_second_generations_execute_checked_bytecode_without_external_tools() {
    let overflow = "fn main()->i64 {return 9223372036854775807+1;}";
    let error = format!(
        "\n#error byte {} integer overflow\n",
        overflow.find('+').unwrap()
    );
    stages::generations(&packed(), &[
        (include_bytes!("../examples/integers.xeno"),0,b"42\n"),
        (include_bytes!("../examples/verified/vector_window.xeno"),0,b"42\n"),
        (include_bytes!("../examples/verified/packed_frame.xeno"),0,b"42\n"),
        (b"fn main()->i64 {let mut path=vec::new(u8);assert fs::cwd(&mut path);assert vec::len(&path)>0;return env::count();}",0,b"0\n"),
        (b"fn move(v:Vec<u8>)->Vec<u8>{return v;} fn main()->i64 {let mut v=vec::new(u8);vec::push(&mut v,u8(42));v=move(v);return i64(vec::pop(&mut v));}",0,b"42\n"),
        (br#"fn main(){io::print("A\0");io::write(255);io::println(io::read());return;}"#,0,b"A\0\xff-1\n"),
        (b"fn main()->i64 {return math::clamp(46, 0, 42);}",0,b"42\n"),
        (b"fn main()->i64 {let n=u64(0xffffffffffffffff); return i64(n / u64(0x600000000000000));}",0,b"42\n"),
        (overflow.as_bytes(),1,error.as_bytes()),
    ]);
}
