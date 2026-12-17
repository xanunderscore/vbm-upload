use std::io::{Cursor, Seek};

use aho_corasick::AhoCorasick;
use bytes::{Buf, Bytes, BytesMut};
use tokio_util::codec::Decoder;

use crate::replay::classifier::ClassifierError;

pub struct ReplayCodec {
    version: i32,
    searcher: AhoCorasick,
}

impl ReplayCodec {
    pub fn new() -> Self {
        Self {
            version: 0,
            searcher: AhoCorasick::new(&[b"VER ", b"ACT+", b"ZONE", b"PAR "]).unwrap(),
        }
    }
}

#[derive(Debug)]
pub enum ReplayFrame {
    Version,
    Zone {
        territory: u16,
        cfc: u16,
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
}

impl Decoder for ReplayCodec {
    type Item = (Option<ReplayFrame>, Bytes);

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
                    let consumed_len = cursor.stream_position().unwrap();
                    let consumed = cursor.into_inner().copy_to_bytes(consumed_len as usize);
                    Ok(Some((Some(r), consumed)))
                }
                Err(ClassifierError::EndOfInput) => Ok(None),
                Err(e) => Err(e),
            }
        } else if src.len() > 4 {
            Ok(Some((None, src.copy_to_bytes(src.len() - 4))))
        } else {
            Ok(None)
        }
    }

    fn decode_eof(&mut self, buf: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        Ok(match self.decode(buf)? {
            None if buf.len() > 0 => Some((None, buf.split().freeze())),
            x => x,
        })
    }
}

impl ReplayCodec {
    fn decode_lookahead<B: Buf>(
        &mut self,
        src: &mut B,
        pattern: u32,
    ) -> Result<ReplayFrame, ClassifierError> {
        match pattern {
            0 => {
                self.version = src.try_get_i32_le()?;
                if self.version < 2 {
                    return Err(ClassifierError::ParseError(format!(
                        "Sorry, {} is too old to parse.",
                        self.version
                    )));
                }
                Ok(ReplayFrame::Version)
            }

            1 => {
                let instance = src.try_get_u64_le()?; // instanceid
                let oid = src.try_get_u32_le()?;
                src.try_get_u32_le()?; // spawnindex
                if self.version >= 26 {
                    src.try_get_u32_le()?; // layoutid
                }
                self.read_string(src)?; // name
                let nameid = if self.version >= 13 {
                    src.try_get_u32_le()? // nameid
                } else {
                    0
                };
                src.try_get_u16_le()?; // actor type
                let class = src.try_get_u8()?; // class
                let level = if self.version >= 12 {
                    src.try_get_i32_le()? // level
                } else {
                    0
                };
                if oid == 0 {
                    return Ok(ReplayFrame::PlayerCreate {
                        instance,
                        class,
                        level,
                    });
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
                cfc: if self.version >= 13 {
                    src.try_get_u16_le()?
                } else {
                    0
                },
            }),

            3 => {
                let slot = src.try_get_i32_le()?;
                src.try_get_u64_le()?; // content id
                let instance = src.try_get_u64_le()?;
                Ok(ReplayFrame::PartySlot { slot, instance })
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
