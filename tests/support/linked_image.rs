pub const RUNNER: &str = r#"
fn main()->i64 {
    let mut image=vec::new(u8);
    let mut b=io::read();
    while b>=0 {
        vec::push(&mut image,u8(b));
        b=io::read();
    }
    let mut input=vec::new(u8);
    vec::push(&mut input,u8(255));
    let mut output=vec::new(u8);
    let code=process::run_image(&image,&input,&mut output);
    let mut i=0;
    while i<vec::len(&output) {
        io::write(i64(vec::get(&output,i)));
        i=i+1;
    }
    return code;
}
"#;

pub fn guest() -> Vec<u8> {
    xeno::compile("fn main()->i64{assert env::count()==0;io::write(io::read());return io::read();}")
        .unwrap()
        .emit_elf()
        .unwrap()
}
