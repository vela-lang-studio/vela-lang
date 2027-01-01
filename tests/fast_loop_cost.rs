#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

#[path = "support/direct_elf.rs"]
mod direct_elf;
use direct_elf::compare;

#[test]
fn strict_loop_bounds_keep_unit_steps_compact_but_do_not_cover_later_writes() {
    let bytes = |step: &str| {
        compare(
            &format!(
                "fn main()->i64 {{
                let mut i=io::read();
                while i<20 {{{step}}}
                return i;
            }}"
            ),
            &[25],
        )
    };
    let extra = bytes("i=i+1;") - bytes("");
    assert!(extra <= 4, "one bounded increment added {extra} bytes");
    for updates in [
        "i=i+2;",
        "i=i+1; i=i+1;",
        "if i>0 {i=9223372036854775807;} i=i+1;",
        "while i<9223372036854775807 {i=i+1;} i=i+1;",
    ] {
        compare(
            &format!(
                "fn main()->i64 {{
                let mut i=9223372036854775806;
                while i<9223372036854775807 {{ {updates} }}
                return i;
            }}"
            ),
            &[],
        );
    }
}
