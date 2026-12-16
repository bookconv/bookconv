//! PalmDOC compression resets its backreferences at each text record.

const WINDOW: usize = 2047;

fn key(bytes: &[u8]) -> usize {
    ((((bytes[0] as usize * 31) ^ bytes[1] as usize) * 31) ^ bytes[2] as usize) & 0xfff
}

pub(super) fn compress(bytes: &[u8]) -> Vec<u8> {
    let mut positions = [usize::MAX; 4096];
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let mut matched = 0;
        let mut distance = 0;
        if bytes.len() - i >= 3 {
            let previous = positions[key(&bytes[i..])];
            distance = i.wrapping_sub(previous);
            if distance <= WINDOW
                && previous < i
                && bytes[previous..previous + 3] == bytes[i..i + 3]
            {
                matched = 3;
                let limit = 10.min(bytes.len() - i);
                while matched < limit && bytes[previous + matched] == bytes[i + matched] {
                    matched += 1;
                }
            }
        }
        let used = if matched >= 3 {
            let code = 0x8000 | ((distance as u16) << 3) | (matched as u16 - 3);
            out.extend_from_slice(&code.to_be_bytes());
            matched
        } else if bytes[i] == b' ' && bytes.get(i + 1).is_some_and(|b| (0x40..=0x7f).contains(b)) {
            out.push(bytes[i + 1] ^ 0x80);
            2
        } else if bytes[i] == 0 || (9..=0x7f).contains(&bytes[i]) {
            out.push(bytes[i]);
            1
        } else {
            let mut end = i + 1;
            while end < bytes.len() && end - i < 8 && !(9..=0x7f).contains(&bytes[end]) {
                end += 1;
            }
            out.push((end - i) as u8);
            out.extend_from_slice(&bytes[i..end]);
            end - i
        };
        for j in i..(i + used).min(bytes.len().saturating_sub(2)) {
            positions[key(&bytes[j..])] = j;
        }
        i += used;
    }
    out
}
