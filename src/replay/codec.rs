use std::io::{Cursor, Seek};

use aho_corasick::AhoCorasick;
use bytes::{Buf, BytesMut};
use tokio_util::codec::Decoder;

use crate::replay::classifier::{ClassifierError, ContentFlags};

pub struct ReplayCodec {
    version: i32,
    searcher: AhoCorasick,
}

impl ReplayCodec {
    pub fn new() -> Self {
        Self {
            version: 0,
            searcher: AhoCorasick::new(&[
                b"VER ", b"ACT+", b"ZONE", b"PAR ", b"CFLG", b"FRAM", b"COM+", b"COM-", b"ACT-", b"DIRU",
            ])
            .unwrap(),
        }
    }
}

#[derive(Debug)]
pub enum ReplayFrame {
    Version {
        version: i32,
        /// QPC ticks per second
        frequency: u64,
    },
    /// start of a game frame, every op after it happened at this time
    FrameStart {
        qpc: u64,
    },
    Zone {
        territory: u16,
        cfc: u16,
    },
    ContentFlags {
        flags: Result<ContentFlags, u32>,
    },
    ActorCreate {
        oid: u32,
        nameid: u32,
        enemy: bool,
    },
    /// a player actor (oid 0); which one is the recorder comes from the party list
    PlayerCreate {
        instance: u64,
        class: u8,
        level: i32,
    },
    /// party slot assignment; slot 0 is always the recording player
    PartySlot {
        slot: i32,
        instance: u64,
    },
    ActorCombat {
        instance: u64,
        in_combat: bool,
    },
    ActorDestroy {
        instance: u64,
    },
    DirectorUpdate {
        update: u32,
    },
}

impl Decoder for ReplayCodec {
    type Item = ReplayFrame;

    type Error = ClassifierError;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        if let Some(pos) = self.searcher.find(&src) {
            let id = pos.pattern().as_u32();
            let index = pos.start();

            src.advance(index);

            let mut cursor = Cursor::new(src);

            cursor.advance(4); // skip tag

            match self.decode_lookahead(&mut cursor, id) {
                Ok(r) => {
                    let consumed = cursor.stream_position().unwrap();
                    cursor.into_inner().advance(consumed as usize);
                    Ok(Some(r))
                }
                Err(ClassifierError::EndOfInput) => Ok(None),
                Err(e) => Err(e),
            }
        } else {
            if src.len() > 4 {
                src.advance(src.len() - 4);
            }
            src.reserve(1);
            Ok(None)
        }
    }

    fn decode_eof(&mut self, buf: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        let result = self.decode(buf);
        buf.clear();
        result
    }
}

impl ReplayCodec {
    fn decode_lookahead<B: Buf>(&mut self, src: &mut B, pattern: u32) -> Result<ReplayFrame, ClassifierError> {
        match pattern {
            0 => {
                self.version = src.try_get_i32_le()?;
                if self.version < 2 {
                    return Err(ClassifierError::ParseError(format!(
                        "Sorry, {} is too old to parse.",
                        self.version
                    )));
                }
                Ok(ReplayFrame::Version {
                    version: self.version,
                    frequency: if self.version >= 10 {
                        src.try_get_u64_le()?
                    } else {
                        10_000_000
                    },
                })
            }

            1 => {
                let instance = src.try_get_u64_le()?; // instanceid
                let oid = src.try_get_u32_le()?;
                src.try_get_u32_le()?; // spawnindex
                if self.version >= 26 {
                    src.try_get_u32_le()?; // layoutid
                }
                self.read_string(src)?; // name
                let mut nameid = 0u32;
                if self.version >= 13 {
                    nameid = src.try_get_u32_le()?; // nameid
                }
                src.try_get_u16_le()?; // actor type
                let class = src.try_get_u8()?; // class
                let level = if self.version >= 12 {
                    src.try_get_i32_le()? // level
                } else {
                    0
                };
                if oid == 0 {
                    return Ok(ReplayFrame::PlayerCreate { instance, class, level });
                }
                // posrot
                src.try_get_f32_le()?;
                src.try_get_f32_le()?;
                src.try_get_f32_le()?;
                src.try_get_f32_le()?;
                src.try_get_f32_le()?; // radius

                // hp
                src.try_get_u32_le()?;
                src.try_get_u32_le()?;
                src.try_get_u32_le()?;
                src.try_get_u32_le()?;
                if self.version >= 24 {
                    src.try_get_u32_le()?; // max mp
                }

                src.try_get_u8()?; // targetable
                Ok(ReplayFrame::ActorCreate {
                    oid,
                    nameid,
                    enemy: src.try_get_u8()? == 0,
                })
            }

            2 => Ok(ReplayFrame::Zone {
                territory: src.try_get_u16_le()?,
                cfc: if self.version >= 13 { src.try_get_u16_le()? } else { 0 },
            }),

            3 => {
                let slot = src.try_get_i32_le()?;
                src.try_get_u64_le()?; // content id
                let instance = src.try_get_u64_le()?;
                Ok(ReplayFrame::PartySlot { slot, instance })
            }

            4 => {
                let raw = src.try_get_u32_le()?;
                Ok(ReplayFrame::ContentFlags {
                    flags: ContentFlags::from_bits(raw).ok_or(raw),
                })
            }

            5 => {
                src.try_get_f64_le()?; // previous update time
                src.try_get_u64_le()?; // gauge
                if self.version >= 18 {
                    src.try_get_u64_le()?; // gauge, second half
                }
                Ok(ReplayFrame::FrameStart {
                    // older logs don't have timestamps
                    qpc: if self.version >= 10 { src.try_get_u64_le()? } else { 0 },
                })
            }

            6 | 7 => Ok(ReplayFrame::ActorCombat {
                instance: src.try_get_u64_le()?,
                in_combat: pattern == 6,
            }),

            8 => Ok(ReplayFrame::ActorDestroy {
                instance: src.try_get_u64_le()?,
            }),

            9 => {
                src.try_get_u32_le()?; // director id
                Ok(ReplayFrame::DirectorUpdate {
                    update: src.try_get_u32_le()?,
                })
            }

            x => unreachable!("{x:?}"),
        }
    }

    fn read_length_encoded<B: Buf>(&mut self, src: &mut B) -> Result<usize, ClassifierError> {
        let mut result = 0usize;
        let mut next_byte;

        let mut shift = 0;
        while shift < 4 * 7 {
            next_byte = src.try_get_u8()?;

            result |= ((next_byte & 0x7F) as usize) << shift;

            if next_byte <= 0x7F {
                return Ok(result);
            }

            shift += 7;
        }

        next_byte = src.try_get_u8()?;
        if next_byte > 0b1111 {
            return Err(ClassifierError::ParseError("invalid int format".into()));
        }

        result |= (next_byte as usize) << (4 * 7);
        Ok(result)
    }

    fn read_string<B: Buf>(&mut self, src: &mut B) -> Result<String, ClassifierError> {
        let mut bytes = vec![0u8; self.read_length_encoded(src)?];
        src.try_copy_to_slice(&mut bytes)?;
        Ok(String::from_utf8_lossy_owned(bytes))
    }
}
