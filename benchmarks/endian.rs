use std::io::Read;

#[cfg(not(matched))]
fn read_be(word: [i64; 8]) -> u64 {
    let read = u64::from_be_bytes(word.map(|v| u8::try_from(v).unwrap()));
    for k in 0..8 {
        assert_eq!(word[k], i64::from(read.to_be_bytes()[k]));
    }
    read
}

#[cfg(matched)]
fn read_be(word: [i64; 8]) -> u64 {
    let [a, b, c, d, e, f, g, h] = word.map(|v| u64::from(u8::try_from(v).unwrap()));
    let read = (a << 56) + (b << 48) + (c << 40) + (d << 32) + (e << 24) + (f << 16) + (g << 8) + h;
    assert_eq!(
        read,
        (a << 56) | (b << 48) | (c << 40) | (d << 32) | (e << 24) | (f << 16) | (g << 8) | h
    );
    read
}

fn main() {
    let mut input = [0u8; 1];
    std::io::stdin().read_exact(&mut input).unwrap();
    let seed = i64::from(input[0]);
    let mut b = Vec::new();
    let mut i = 0i64;
    while i < 1032 {
        b.push((i ^ seed) & 255);
        i += 1;
    }
    i = 0;
    let mut x = u64::try_from(seed).unwrap();
    while i < 2000000 {
        let pos = usize::try_from((i * 17) & 1023).unwrap();
        let length = b.len();
        assert!(pos <= length - 8);
        let window = &mut b[pos..pos + 8];
        let word: [i64; 8] = window[..].try_into().unwrap();
        let read = read_be(word);
        x = read ^ x ^ u64::try_from(i).unwrap();
        window.copy_from_slice(&x.to_le_bytes().map(i64::from));
        for k in 0..8 {
            assert_eq!(window[k], i64::from(x.to_le_bytes()[k]));
        }
        assert_eq!(b.len(), length);
        i += 1;
    }
    println!("{}", i64::try_from(x >> 1).unwrap());
}
