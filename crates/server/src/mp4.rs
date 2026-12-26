//! As much about MP4 as the service has to know: where a picture stands that needs no other one before it,
//! and how long a video is.

use std::io::{self, Read, Seek, SeekFrom};

type Name = [u8; 4];

/// Whether a piece of the live picture can be shown without the pieces before it.
pub fn starts_anew(piece: &[u8]) -> bool {
    /// This picture needs others.
    const DEPENDS: u32 = 0x0001_0000;
    let flags = || {
        let fragment = find(piece, b"moof")?;
        let track = find(fragment, b"traf")?;
        let run = find(track, b"trun")?;
        // The flags of the first picture stand here, or else those of all pictures stand in front.
        first_flags(run).or_else(|| usual_flags(find(track, b"tfhd")?))
    };
    flags().is_some_and(|flags| flags & DEPENDS == 0)
}

fn first_flags(run: &[u8]) -> Option<u32> {
    let present = number(run, 0)?;
    let offset = 4 * usize::from(present & 0x1 != 0);
    if present & 0x4 != 0 {
        return number(run, 8 + offset);
    }
    let before = 4 * (present & 0x100 != 0) as usize + 4 * (present & 0x200 != 0) as usize;
    (present & 0x400 != 0).then(|| number(run, 8 + offset + before))?
}

fn usual_flags(head: &[u8]) -> Option<u32> {
    let present = number(head, 0)?;
    let before: usize = [(0x1, 8), (0x2, 4), (0x8, 4), (0x10, 4)]
        .iter()
        .filter(|(bit, _)| present & bit != 0)
        .map(|(_, size)| size)
        .sum();
    (present & 0x20 != 0).then(|| number(head, 8 + before))?
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at + 4)?;
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

/// The content of the first box with this name.
fn find<'a>(mut bytes: &'a [u8], name: &Name) -> Option<&'a [u8]> {
    loop {
        let size = number(bytes, 0)? as usize;
        let content = bytes.get(8..size)?;
        if bytes.get(4..8)? == name {
            return Some(content);
        }
        bytes = &bytes[size..];
    }
}

/// How many seconds a video lasts. `None` if it does not say.
pub fn seconds(video: &mut (impl Read + Seek)) -> io::Result<Option<u16>> {
    // The description stands in front of the pictures, or behind them.
    let end = video.seek(SeekFrom::End(0))?;
    let mut at = 0;
    while at + 8 <= end {
        video.seek(SeekFrom::Start(at))?;
        let mut head = [0; 16];
        video.read_exact(&mut head[..8])?;
        let mut begins = 8;
        let mut size = u64::from(number(&head, 0).unwrap_or(0));
        if size == 1 {
            video.read_exact(&mut head[8..])?;
            begins = 16;
            size = u64::from(number(&head, 8).unwrap_or(0)) << 32
                | u64::from(number(&head, 12).unwrap_or(0));
        }
        if head[4..8] == *b"moov" {
            let mut description = Vec::new();
            let size = size.saturating_sub(begins).min(1024 * 1024);
            video.take(size).read_to_end(&mut description)?;
            return Ok(find(&description, b"mvhd").and_then(length));
        }
        if size < begins {
            break;
        }
        at += size;
    }
    Ok(None)
}

fn length(head: &[u8]) -> Option<u16> {
    let (scale, length) = if head.first()? == &1 {
        let length = u64::from(number(head, 24)?) << 32 | u64::from(number(head, 28)?);
        (number(head, 20)?, length)
    } else {
        (number(head, 12)?, u64::from(number(head, 16)?))
    };
    let seconds = length.checked_add(u64::from(scale) / 2)? / u64::from(scale).max(1);
    u16::try_from(seconds).ok().filter(|_| scale > 0)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A piece as the camera program sends it, with something in it to know it by.
    pub fn picture(whole: bool, content: &[u8]) -> Vec<u8> {
        let flags = if whole { 0x0200_0000 } else { 0x0101_0000 };
        let track = piece(&[0x0002_0038, 1, 0xbb8, 0x7644, flags], &[0x1, 1, 0x6c]);
        [&track[..], content].concat()
    }

    fn boxed(name: &str, content: &[u8]) -> Vec<u8> {
        let size = u32::try_from(content.len() + 8).expect("small");
        [&size.to_be_bytes(), name.as_bytes(), content].concat()
    }

    fn piece(head: &[u32], run: &[u32]) -> Vec<u8> {
        let words = |words: &[u32]| {
            words
                .iter()
                .flat_map(|w| w.to_be_bytes())
                .collect::<Vec<_>>()
        };
        let track = [
            boxed("tfhd", &words(head)),
            boxed("tfdt", &[0; 12]),
            boxed("trun", &words(run)),
        ]
        .concat();
        let fragment = [boxed("mfhd", &[0; 8]), boxed("traf", &track)].concat();
        [boxed("moof", &fragment), boxed("mdat", b"picture")].concat()
    }

    /// The numbers are those that the camera program really sends.
    #[test]
    fn a_whole_picture_is_told_from_one_that_needs_others() {
        let run = [0x0000_0001, 1, 0x6c];
        assert!(starts_anew(&piece(
            &[0x0002_0038, 1, 0x5b, 0xc842, 0x0200_0000],
            &run
        )));
        assert!(!starts_anew(&piece(
            &[0x0002_0038, 1, 0xbb8, 0x7644, 0x0101_0000],
            &run
        )));
    }

    #[test]
    fn the_first_picture_of_a_run_may_say_it_itself() {
        let head = [0x0002_0020, 1, 0x0101_0000];
        assert!(starts_anew(&piece(&head, &[0x5, 2, 0x6c, 0x0200_0000])));
        assert!(!starts_anew(&piece(&head, &[0x1, 2, 0x6c])));
        assert!(starts_anew(&piece(
            &head,
            &[0x701, 1, 0x6c, 3000, 5000, 0x0200_0000]
        )));
    }

    #[test]
    fn nonsense_is_not_a_picture() {
        let whole = piece(&[0x0002_0020, 1, 0x0200_0000], &[0x1, 1, 0x6c]);
        for end in 0..whole.len() - 16 {
            assert!(!starts_anew(&whole[..end]), "{end}");
        }
        assert!(!starts_anew(&[0; 64]));
    }

    #[test]
    fn a_video_says_how_long_it_is() {
        let mut head = vec![0; 100];
        head[12..16].copy_from_slice(&1000_u32.to_be_bytes());
        head[16..20].copy_from_slice(&16_700_u32.to_be_bytes());
        let description = boxed("moov", &boxed("mvhd", &head));
        let video = [
            boxed("ftyp", b"isom"),
            boxed("mdat", &[7; 900]),
            description,
        ]
        .concat();
        assert_eq!(
            seconds(&mut io::Cursor::new(video)).expect("read"),
            Some(17)
        );
        assert_eq!(
            seconds(&mut io::Cursor::new(vec![0; 40])).expect("read"),
            None
        );
        assert_eq!(
            seconds(&mut io::Cursor::new(Vec::new())).expect("read"),
            None
        );
    }
}
