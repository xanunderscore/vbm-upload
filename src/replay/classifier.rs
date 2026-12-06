use std::{collections::HashSet, pin::Pin};

use async_compression::tokio::bufread::BrotliDecoder;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt, BufReader};

use crate::replay::ops::{self, ReplayOp as _};
use crate::replay::parser::ReplayParser;

macro_rules! fail {
    ($($s:tt)+) => {
        return Err($crate::replay::classifier::ClassifierError::ParseError(format!($($s)+)))
    }
}
pub(crate) use fail;

macro_rules! ensure {
    ($cond:expr, $($t:tt)+) => {
        if !$cond {
            fail!($($t)+)
        }
    }
}
pub(crate) use ensure;

#[derive(Error, Debug)]
pub enum ClassifierError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("Unrecognized file header {:?}", std::str::from_utf8(.0))]
    UnrecognizedHeader([u8; 4]),
    #[error("Unrecognized tag {:?}", std::str::from_utf8(.0))]
    UnrecognizedTag([u8; 4]),
    #[error("Parse error: {0}")]
    ParseError(String),
}

#[derive(Debug, Default)]
pub struct Classifier {
    pub zones: HashSet<u16>,
    pub cfcs: HashSet<u16>,
    pub seen_enemies: HashSet<u32>,
}

impl Classifier {
    pub async fn run<R: AsyncRead + Unpin>(input: R) -> Result<Self, ClassifierError> {
        let mut input = BufReader::new(input);
        let mut magic = [0u8; 4];

        input.read_exact(&mut magic).await?;

        let reader: Pin<Box<dyn AsyncRead>> = match &magic {
            b"BLCB" => Box::pin(BrotliDecoder::new(input)),
            b"BLOG" => Box::pin(input),
            _ => return Err(ClassifierError::UnrecognizedHeader(magic)),
        };

        let mut parser = ReplayParser::new(reader);

        let this = Self::run_impl(&mut parser).await;

        tokio::io::copy(&mut *parser, &mut tokio::io::sink()).await?; // we need to consume the entire reader, otherwise the write end blocks

        this
    }

    async fn run_impl<R: AsyncRead + Unpin>(
        parser: &mut ReplayParser<R>,
    ) -> Result<Self, ClassifierError> {
        let mut this = Classifier::default();

        macro_rules! eat {
            ($t:ty) => {
                <$t>::consume(parser).await?
            };
        }

        while let Some(op) = parser.next_operation().await? {
            match &op {
                b"VER " => eat!(ops::Version),
                b"FRAM" => eat!(ops::FrameStart),
                b"DIRU" => eat!([u32; 6]),
                b"ARND" => eat!([u64; 2]),
                b"ATG+" => eat!(u64),
                b"AVIS" => eat!((u64, u16)),
                b"LEME" => eat!((u8, u8, Vec<u8>)),
                b"PAR " => eat!(ops::PartyModify),
                b"CLST" => eat!([i32; 3]),
                b"CBLU" => eat!(ops::List<u32>),
                b"CBST" => eat!(ops::List<u8>),
                b"CLVL" => eat!(ops::List<i16>),
                b"CPET" => eat!((u64, u8, u8)),
                b"CHOC" => eat!(ops::Chocobo),
                b"HATE" => eat!(ops::Hate),
                b"INVT" => eat!([u32; 2]),
                b"LB  " => eat!([i32; 2]),
                b"IPCX" => eat!([u32; 5]),
                b"RTT " => eat!(f32),
                b"RROL" => eat!([u8; 8]),
                b"IPCS" => eat!(ops::ServerIpc),
                b"EVTS" => eat!((u64, u8)),
                b"HP  " => eat!((u64, ops::ActorHp)),
                b"MOVE" => {
                    if parser.version < 10 {
                        eat!(String);
                    } else {
                        eat!((u64, [f32; 3], f32));
                    }
                }
                b"STA+" => eat!(ops::ActorStatus<true>),
                b"STA-" => eat!(ops::ActorStatus<false>),
                b"APO+" => eat!(ops::ActorPosRaw<true>),
                b"ARO+" => eat!(ops::ActorRotRaw<true>),
                b"ARO-" => eat!(ops::ActorRotRaw<false>),
                b"AIE+" => eat!(ops::ActorIncomingEffect<true>),
                b"AIE-" => eat!(ops::ActorIncomingEffect<false>),
                b"CST!" => eat!(ops::ActorCastEvent),
                b"CST+" => eat!(ops::ActorCastInfo<true>),
                b"CST-" => eat!(ops::ActorCastInfo<false>),
                b"ER  " => eat!((u64, u32, i32)),
                b"TARG" => eat!((u64, u64)),
                b"RMOV" => eat!((f32, f32)),
                b"RMOD" => eat!(u8),
                b"RACT" => eat!(ops::List<ops::ReplaySimpleEntry, u32>),
                b"RPRE" => eat!(Vec<u8>),
                b"RPRI" => eat!(ops::ReplayPrios),
                b"CLAR" => eat!(ops::ActionRequest),
                b"CLAL" => eat!(f32),
                b"CLMV" => eat!(f32),
                b"CLCD" => eat!(ops::Cooldowns),
                b"CLCB" => eat!((u32, f32)),
                b"CLPR" => eat!([f32; 4]),
                b"NENP" => eat!((u64, bool)),
                b"EANM" => eat!((u64, u16, u16)),
                b"SLOG" => eat!((u32, ops::List<i32, u32>)),
                b"COM+" => eat!(u64),
                b"ZONE" => {
                    let z = ops::ZoneChange::parse(parser).await?;
                    if z.tt > 0 {
                        this.zones.insert(z.tt);
                    }
                    if z.cfc > 0 {
                        this.cfcs.insert(z.cfc);
                    }
                }
                b"ACT+" => {
                    let c = ops::ActorCreate::parse(parser).await?;
                    if c.oid > 0 {
                        this.seen_enemies.insert(c.oid);
                    }
                }
                b"ACT-" => eat!(u64),
                xs => return Err(ClassifierError::UnrecognizedTag(*xs)),
            }
        }

        Ok(this)
    }
}

#[tokio::test]
async fn test_classifier() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::init_from_env(env_logger::Env::default().default_filter_or("debug"));

    let contents = tokio::fs::File::open("tests/DunScaith_BLM100_2026_12_03_21_21_31.log").await?;

    let klass = Classifier::run(contents).await.map_err(|e| {
        error!("{e}");
        e
    })?;

    info!("{klass:?}");

    Ok(())
}
