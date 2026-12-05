// MurmurHash3 x86_32 — the hash GameData uses for key names and enum values.
// Verified against the game's table: murmur3("AttackByWeapon") == 0xB58C29C3.
pub fn murmur3(input: &str) -> u32 {
    let data = input.as_bytes();
    const C1: u32 = 0xcc9e2d51;
    const C2: u32 = 0x1b873593;
    let mut h: u32 = 0;
    let n = data.len() & !3;
    let mut i = 0;
    while i < n {
        let mut k = data[i] as u32
            | ((data[i + 1] as u32) << 8)
            | ((data[i + 2] as u32) << 16)
            | ((data[i + 3] as u32) << 24);
        k = k.wrapping_mul(C1);
        k = k.rotate_left(15);
        k = k.wrapping_mul(C2);
        h ^= k;
        h = h.rotate_left(13);
        h = h.wrapping_mul(5).wrapping_add(0xe6546b64);
        i += 4;
    }
    let mut k = 0u32;
    let r = data.len() & 3;
    if r == 3 { k ^= (data[n + 2] as u32) << 16; }
    if r >= 2 { k ^= (data[n + 1] as u32) << 8; }
    if r >= 1 {
        k ^= data[n] as u32;
        k = k.wrapping_mul(C1);
        k = k.rotate_left(15);
        k = k.wrapping_mul(C2);
        h ^= k;
    }
    h ^= data.len() as u32;
    h ^= h >> 16;
    h = h.wrapping_mul(0x85ebca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2ae35);
    h ^= h >> 16;
    h
}

pub fn hex32(n: u32) -> String { format!("0x{:08X}", n) }
pub fn hex64(n: u64) -> String { format!("0x{:016X}", n) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_hashes() {
        assert_eq!(murmur3("AttackByWeapon"), 0xB58C29C3);
    }
}
