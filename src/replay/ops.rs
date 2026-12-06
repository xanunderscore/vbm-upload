#![allow(dead_code)]
use std::{io, marker::PhantomData, mem::MaybeUninit};

use replay_derive::ReplayOp;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::replay::{
    classifier::{ensure, fail},
    parser::ReplayParser,
};

pub trait ReplayOp: Sized {
    async fn parse<R: AsyncRead + Unpin>(
        parser: &mut ReplayParser<R>,
    ) -> Result<Self, crate::replay::classifier::ClassifierError>;

    async fn consume<R: AsyncRead + Unpin>(
        parser: &mut ReplayParser<R>,
    ) -> Result<(), crate::replay::classifier::ClassifierError> {
        Self::parse(parser).await?;
        Ok(())
    }
}

impl ReplayOp for () {
    async fn parse<R: AsyncRead + Unpin>(
        _: &mut ReplayParser<R>,
    ) -> Result<Self, crate::replay::classifier::ClassifierError> {
        Ok(())
    }
}

macro_rules! op_num {
    ($t:ident) => {
        impl ReplayOp for $t {
            async fn parse<R: AsyncRead + Unpin>(
                parser: &mut ReplayParser<R>,
            ) -> Result<Self, crate::replay::classifier::ClassifierError> {
                paste::paste! { parser.[< read_ $t _le>]() }
                    .await
                    .map_err(|e| e.into())
            }
        }
    };

    ($($t:ident),+) => {
        $(op_num!($t);)+
    }
}

op_num!(i16, u16, i32, u32, f32, i64, u64, f64);

impl ReplayOp for u8 {
    async fn parse<R: AsyncRead + Unpin>(
        parser: &mut ReplayParser<R>,
    ) -> Result<Self, crate::replay::classifier::ClassifierError> {
        Ok(parser.read_u8().await?)
    }
}

impl ReplayOp for i8 {
    async fn parse<R: AsyncRead + Unpin>(
        parser: &mut ReplayParser<R>,
    ) -> Result<Self, crate::replay::classifier::ClassifierError> {
        Ok(parser.read_i8().await?)
    }
}

impl ReplayOp for bool {
    async fn parse<R: AsyncRead + Unpin>(
        parser: &mut ReplayParser<R>,
    ) -> Result<Self, crate::replay::classifier::ClassifierError> {
        Ok(parser.read_u8().await? > 0)
    }
}

impl ReplayOp for String {
    async fn parse<R: AsyncRead + Unpin>(
        parser: &mut ReplayParser<R>,
    ) -> Result<Self, crate::replay::classifier::ClassifierError> {
        let mut bytes = vec![0u8; parser.read_length_encoded().await?];
        parser.read_exact(&mut bytes).await?;
        Ok(String::from_utf8_lossy_owned(bytes))
    }
}

macro_rules! impl_n {
    ($($t:ident),+) => {
        impl<$($t: ReplayOp),+> ReplayOp for ($($t),+) {
            async fn parse<R: AsyncRead + Unpin>(
                parser: &mut ReplayParser<R>,
            ) -> Result<Self, crate::replay::classifier::ClassifierError> {
                Ok(($($t::parse(parser).await?),+))
            }
        }
    }
}

impl_n!(A, B);
impl_n!(A, B, C);

impl<const N: usize, T: ReplayOp> ReplayOp for [T; N] {
    async fn parse<R: AsyncRead + Unpin>(
        parser: &mut ReplayParser<R>,
    ) -> Result<Self, crate::replay::classifier::ClassifierError> {
        let mut contents = unsafe { MaybeUninit::<[T; N]>::zeroed().assume_init() };
        let mut j = 0usize;
        for _ in 0..N {
            contents[j] = T::parse(parser).await?;
            j += 1;
        }
        Ok(contents)
    }
}

impl ReplayOp for Vec<u8> {
    async fn parse<R: AsyncRead + Unpin>(
        parser: &mut ReplayParser<R>,
    ) -> Result<Self, crate::replay::classifier::ClassifierError> {
        let len = i32::parse(parser)
            .await?
            .try_into()
            .expect("length is negative");
        let mut v = vec![0u8; len];
        parser.read_exact(&mut v).await?;
        Ok(v)
    }
}

#[derive(Debug)]
pub struct List<Item, Length = u8> {
    items: Vec<Item>,
    len: Length,
}

impl<T: ReplayOp, C: ReplayOp + Into<u32> + Copy> ReplayOp for List<T, C> {
    async fn parse<R: AsyncRead + Unpin>(
        parser: &mut ReplayParser<R>,
    ) -> Result<Self, crate::replay::classifier::ClassifierError> {
        let len = C::parse(parser).await?;

        let mut items = Vec::with_capacity(len.into() as usize);

        for _ in 0..items.capacity() {
            items.push(<T>::parse(parser).await?);
        }

        Ok(Self { len, items })
    }
}

#[derive(Debug)]
pub struct Optional<const U: bool, T>(Option<T>);

impl<const U: bool, T: ReplayOp> ReplayOp for Optional<U, T> {
    async fn parse<R: AsyncRead + Unpin>(
        parser: &mut ReplayParser<R>,
    ) -> Result<Self, crate::replay::classifier::ClassifierError> {
        Ok(Self(if U {
            Some(T::parse(parser).await?)
        } else {
            None
        }))
    }
}

pub struct Version {
    pub qpf: u64,
    pub game_version: String,
    _timestamp: i64,
}

impl ReplayOp for Version {
    async fn parse<R: AsyncRead + Unpin>(
        parser: &mut ReplayParser<R>,
    ) -> Result<Self, crate::replay::classifier::ClassifierError> {
        parser.version = i32::parse(parser).await?;
        ensure!(
            parser.version >= 2,
            "Version is too old and not supported, sorry."
        );

        Ok(Version {
            qpf: if parser.version >= 10 {
                u64::parse(parser).await?
            } else {
                0
            },
            game_version: if parser.version >= 11 {
                String::parse(parser).await?
            } else {
                Default::default()
            },
            _timestamp: i64::parse(parser).await?,
        })
    }
}

#[derive(Debug, ReplayOp)]
pub struct FrameStart {
    prev_update: f64,
    _void: (),
    gauge_1: u64,
    #[op(since = 18)]
    gauge_2: u64,
    #[op(since = 10)]
    qpc: FrameQpc,
    #[op(since = 16)]
    azimuth: f32,
}

#[derive(Debug, ReplayOp, Default)]
pub struct FrameQpc {
    qpc: u64,
    index: u32,
    duration_raw: f32,
    duration: f32,
    tickspeed_mult: f32,
}

#[derive(Debug, ReplayOp)]
pub struct ZoneChange {
    pub tt: u16,
    #[op(since = 13)]
    pub cfc: u16,
}

#[derive(Debug, ReplayOp)]
#[op(min_version = 10)]
pub struct ActorCreate {
    instanceid: u64,
    pub oid: u32,
    spawn_index: i32,
    #[op(since = 26)]
    layout_id: u32,
    pub name: String,
    #[op(since = 13)]
    name_id: u32,
    actor_type: u16,
    class: u8,
    #[op(since = 12)]
    level: i32,
    x: f32,
    y: f32,
    z: f32,
    w: f32,
    hitbox_radius: f32,
    hp: ActorHp,
    is_targetable: bool,
    is_ally: bool,
    owner_id: u64,
    #[op(since = 14)]
    fate_id: u32,
}

#[derive(Debug, ReplayOp)]
pub struct ActorHp {
    curhp: u32,
    maxhp: u32,
    shield: u32,
    curmp: u32,
    #[op(since = 24)]
    maxmp: u32,
}

#[derive(Debug, ReplayOp)]
pub struct PartyModify {
    slot: i32,
    contentid: u64,
    instanceid: u64,
    #[op(since = 15)]
    cutscene: bool,
    #[op(since = 15, before = 31)]
    name: String,
    #[op(since = 32)]
    letter: i8,
}

#[derive(Debug, ReplayOp)]
pub struct Chocobo {
    instanceid: u64,
    stance: u8,
    time_left: f32,
    #[op(since = 30)]
    stable: bool,
}

#[derive(Debug, ReplayOp)]
pub struct Hate {
    target_id: u64,
    targets: List<HateTarget, u32>,
}

#[derive(Debug, ReplayOp)]
pub struct HateTarget {
    instance_id: u64,
    hate: i32,
}

#[derive(Debug, ReplayOp)]
pub struct ServerIpc {
    packetid: i32,
    upcode: u16,
    epoch: u32,
    source_server_actor: u32,
    ts: i64,
    payload: Vec<u8>,
}

#[derive(ReplayOp, Debug)]
pub struct ActorStatus<const U: bool> {
    instanceid: u64,
    index: i32,
    value: Optional<U, Status>,
}

#[derive(ReplayOp, Debug)]
pub struct Status {
    id: u32,
    extra: u16,
    expire: i64,
    source: u64,
}

#[derive(ReplayOp, Debug)]
pub struct ActorPosRaw<const U: bool> {
    instanceid: u64,
    pos: Optional<U, [f32; 3]>,
}

#[derive(ReplayOp, Debug)]
pub struct ActorRotRaw<const U: bool> {
    instanceid: u64,
    rot: Optional<U, f32>,
}

#[derive(ReplayOp, Debug)]
pub struct ActorIncomingEffect<const U: bool> {
    instanceid: u64,
    index: i32,
    effect: Optional<U, IncomingEffectValue>,
}

#[derive(ReplayOp, Debug)]
pub struct IncomingEffectValue {
    global_seq: u32,
    target_index: i32,
    source: u64,
    action: u32,
    effects: ActionEffects,
}

#[derive(ReplayOp, Debug)]
pub struct ActionEffects([u64; 8]);

#[derive(ReplayOp, Debug)]
pub struct ActorCastEvent {
    instanceid: u64,
    action: u32,
    main_target: u64,
    animation_lock: f32,
    max_targets: u32,
    #[op(since = 6)]
    target_pos: [f32; 3],
    #[op(since = 7)]
    global_seq: u32,
    #[op(since = 9)]
    source_seq: u32,
    #[op(since = 21)]
    rotation: f32,
    targets: CastEventTargets,
}

#[derive(ReplayOp, Debug)]
pub struct CastEventTargets(List<(u64, ActionEffects), u32>);

#[derive(ReplayOp, Debug)]
pub struct ReplaySimpleEntry {
    action: u32,
    target: u64,
    priority: f32,
    cast_time: f32,
    pos: [f32; 3],
}

#[derive(ReplayOp, Debug)]
pub struct ActionRequest {
    action: u32,
    target: u64,
    pos: [f32; 3],
    source_seq: u32,
    initial_anim_lock: f32,
    initial_cast: (f32, f32),
    initial_recast: (f32, f32),
}

#[derive(ReplayOp, Debug)]
pub struct Cooldowns {
    reset: bool,
    cooldowns: List<(u8, f32, f32), u8>,
}

#[derive(ReplayOp, Debug)]
pub struct ActorCastInfo<const U: bool> {
    instanceid: u64,
    cast_info: Optional<U, CastInfo>,
}

#[derive(ReplayOp, Debug)]
pub struct CastInfo {
    action: u32,
    target: u64,
    loc: [f32; 3],
    time: CastInfoTime,
    interruptible: bool,
    rotation: f32,
}

#[derive(Debug)]
struct CastInfoTime;

impl ReplayOp for CastInfoTime {
    async fn parse<R: AsyncRead + Unpin>(
        parser: &mut ReplayParser<R>,
    ) -> Result<Self, crate::replay::classifier::ClassifierError> {
        if parser.version >= 17 {
            <[f32; 2]>::consume(parser).await?;
        } else {
            <(i64, f32)>::consume(parser).await?;
        }

        Ok(Self)
    }
}

#[derive(Debug, ReplayOp)]
pub struct ReplayPrios(List<ReplayPrio, u32>);

#[derive(Debug, ReplayOp)]
pub struct ReplayPrio {
    instanceid: u64,
    prio: i32,
    trace: List<(i32, String), u32>,
}
