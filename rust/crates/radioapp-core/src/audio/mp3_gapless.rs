use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mp3GaplessInfo {
    pub encoder_delay_samples: i32,
    pub encoder_padding_samples: i32,
    pub has_lame_tag: bool,
}

const MP3_DECODER_DELAY_SAMPLES: i32 = 529;

/// Parses MP3 ID3v2 + MPEG frame + Xing/Info/LAME headers for exact encoder delay and padding.
pub fn parse_mp3_gapless_file(file_path: &Path) -> Mp3GaplessInfo {
    let is_mp3 = file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("mp3"))
        .unwrap_or(false);
    if !is_mp3 {
        return Mp3GaplessInfo::default();
    }
    match File::open(file_path) {
        Ok(mut f) => parse_mp3_gapless_reader(&mut f),
        Err(_) => Mp3GaplessInfo::default(),
    }
}

pub fn parse_mp3_gapless_reader<R: Read + Seek>(reader: &mut R) -> Mp3GaplessInfo {
    let mut start_offset: u64 = 0;
    let mut id3_header = [0u8; 10];
    if reader.read_exact(&mut id3_header).is_ok()
        && &id3_header[0..3] == b"ID3"
    {
        let tag_size = (((id3_header[6] & 0x7F) as u64) << 21)
            | (((id3_header[7] & 0x7F) as u64) << 14)
            | (((id3_header[8] & 0x7F) as u64) << 7)
            | ((id3_header[9] & 0x7F) as u64);
        start_offset = 10 + tag_size;
        if (id3_header[5] & 0x10) != 0 {
            start_offset += 10;
        }
    }

    let _ = reader.seek(SeekFrom::Start(start_offset));

    let mut scan = vec![0u8; 8192];
    let bytes_read = match reader.read(&mut scan) {
        Ok(n) => n,
        Err(_) => return Mp3GaplessInfo::default(),
    };
    if bytes_read < 200 {
        return Mp3GaplessInfo::default();
    }

    let xing_index = find_ascii_tag(&scan[..bytes_read], b"Xing")
        .or_else(|| find_ascii_tag(&scan[..bytes_read], b"Info"));
    let Some(xing_idx) = xing_index else {
        return Mp3GaplessInfo::default();
    };
    if xing_idx + 150 >= bytes_read {
        return Mp3GaplessInfo::default();
    }

    let lame_start = xing_idx + 120;
    let delay_offset = lame_start + 21;
    if delay_offset + 2 >= bytes_read {
        return Mp3GaplessInfo::default();
    }

    let tag_prefix = &scan[lame_start..lame_start + 4];
    let is_known = matches!(tag_prefix, b"LAME" | b"Lavf" | b"Lavc" | b"GOGO" | b"L3.9");
    if !is_known {
        return Mp3GaplessInfo::default();
    }

    let b0 = scan[delay_offset] as i32;
    let b1 = scan[delay_offset + 1] as i32;
    let b2 = scan[delay_offset + 2] as i32;

    let encoder_delay = (b0 << 4) | (b1 >> 4);
    let encoder_padding = ((b1 & 0x0F) << 8) | b2;
    if !(0..=4095).contains(&encoder_delay) || !(0..=4095).contains(&encoder_padding) {
        return Mp3GaplessInfo::default();
    }

    Mp3GaplessInfo {
        encoder_delay_samples: encoder_delay + MP3_DECODER_DELAY_SAMPLES,
        encoder_padding_samples: encoder_padding,
        has_lame_tag: true,
    }
}

fn find_ascii_tag(buf: &[u8], tag: &[u8; 4]) -> Option<usize> {
    if buf.len() < 4 {
        return None;
    }
    buf.windows(4).position(|w| w == tag)
}
