use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use pumpkin_protocol::bedrock::server::text::SText;
use pumpkin_protocol::codec::bit_set::BitSet;
use pumpkin_protocol::codec::var_int::VarInt;
use pumpkin_protocol::java::client::play::{
    CDisguisedChatMessage, CPlayerChatMessage, FilterType, PreviousMessage,
};
use pumpkin_util::text::TextComponent;
use uuid::Uuid;

use crate::entity::player::Player;

/// Mask specifying how a message should be filtered for a receiving client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilterMask {
    PassThrough,
    FullyFiltered,
    PartiallyFiltered(BitSet),
}

impl FilterMask {
    pub const PASS_THROUGH: Self = Self::PassThrough;
    pub const FULLY_FILTERED: Self = Self::FullyFiltered;

    #[must_use]
    pub const fn is_pass_through(&self) -> bool {
        matches!(self, Self::PassThrough)
    }

    #[must_use]
    pub const fn is_fully_filtered(&self) -> bool {
        matches!(self, Self::FullyFiltered)
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.is_pass_through()
    }

    #[must_use]
    pub fn to_filter_type(&self) -> FilterType {
        match self {
            Self::PassThrough => FilterType::PassThrough,
            Self::FullyFiltered => FilterType::FullyFiltered,
            Self::PartiallyFiltered(bits) => FilterType::PartiallyFiltered(bits.clone()),
        }
    }

    #[must_use]
    pub fn from_filter_type(filter_type: FilterType) -> Self {
        match filter_type {
            FilterType::PassThrough => Self::PassThrough,
            FilterType::FullyFiltered => Self::FullyFiltered,
            FilterType::PartiallyFiltered(bits) => Self::PartiallyFiltered(bits),
        }
    }

    #[must_use]
    pub fn apply(&self, text: &str) -> Option<String> {
        match self {
            Self::PassThrough => Some(text.to_string()),
            Self::FullyFiltered => None,
            Self::PartiallyFiltered(bits) => {
                let mut chars = Vec::with_capacity(text.len());
                for (i, c) in text.chars().enumerate() {
                    if bits.get_bit(i) {
                        chars.push('#');
                    } else {
                        chars.push(c);
                    }
                }
                Some(chars.into_iter().collect())
            }
        }
    }

    #[must_use]
    pub fn filter_component(&self, component: &TextComponent) -> Option<TextComponent> {
        match self {
            Self::PassThrough => Some(component.clone()),
            Self::FullyFiltered => None,
            Self::PartiallyFiltered(_) => {
                let text = component.clone().get_text();
                self.apply(&text).map(|filtered_str| {
                    let mut comp = component.clone();
                    comp.0.content = Box::new(pumpkin_util::text::TextContent::Text {
                        text: filtered_str.into(),
                    });
                    comp
                })
            }
        }
    }
}

/// Identifies the sender, session, and index of a chat message in the secure chat chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedMessageLink {
    pub index: i32,
    pub sender: Uuid,
    pub session_id: Uuid,
}

impl SignedMessageLink {
    #[must_use]
    pub const fn unsigned(sender: Uuid) -> Self {
        Self {
            index: 0,
            sender,
            session_id: Uuid::nil(),
        }
    }

    #[must_use]
    pub const fn new(index: i32, sender: Uuid, session_id: Uuid) -> Self {
        Self {
            index,
            sender,
            session_id,
        }
    }
}

/// Signed body of a chat message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedMessageBody {
    pub content: String,
    pub time_stamp: i64,
    pub salt: i64,
    pub last_seen: Vec<Box<[u8]>>,
}

impl SignedMessageBody {
    #[must_use]
    pub const fn unsigned(content: String) -> Self {
        Self {
            content,
            time_stamp: 0,
            salt: 0,
            last_seen: Vec::new(),
        }
    }

    #[must_use]
    pub const fn new(
        content: String,
        time_stamp: i64,
        salt: i64,
        last_seen: Vec<Box<[u8]>>,
    ) -> Self {
        Self {
            content,
            time_stamp,
            salt,
            last_seen,
        }
    }
}

/// Represents a chat message sent by a player or the system, with optional digital signature and filter mask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerChatMessage {
    pub link: SignedMessageLink,
    pub signature: Option<Box<[u8]>>,
    pub signed_body: SignedMessageBody,
    pub unsigned_content: Option<TextComponent>,
    pub filter_mask: FilterMask,
}

impl PlayerChatMessage {
    pub const SYSTEM_SENDER: Uuid = Uuid::nil();
    pub const MESSAGE_EXPIRES_AFTER_SERVER: Duration = Duration::from_mins(5);
    pub const MESSAGE_EXPIRES_AFTER_CLIENT: Duration = Duration::from_mins(7);

    #[must_use]
    pub const fn system(content: String) -> Self {
        Self::unsigned(Self::SYSTEM_SENDER, content)
    }

    #[must_use]
    pub const fn unsigned(sender: Uuid, content: String) -> Self {
        let body = SignedMessageBody::unsigned(content);
        let link = SignedMessageLink::unsigned(sender);
        Self {
            link,
            signature: None,
            signed_body: body,
            unsigned_content: None,
            filter_mask: FilterMask::PassThrough,
        }
    }

    #[must_use]
    pub const fn new(
        link: SignedMessageLink,
        signature: Option<Box<[u8]>>,
        signed_body: SignedMessageBody,
        unsigned_content: Option<TextComponent>,
        filter_mask: FilterMask,
    ) -> Self {
        Self {
            link,
            signature,
            signed_body,
            unsigned_content,
            filter_mask,
        }
    }

    #[must_use]
    pub fn with_unsigned_content(mut self, content: TextComponent) -> Self {
        let is_same = match &*content.0.content {
            pumpkin_util::text::TextContent::Text { text } => text == &self.signed_body.content,
            _ => false,
        };
        self.unsigned_content = if is_same { None } else { Some(content) };
        self
    }

    #[must_use]
    pub fn remove_unsigned_content(mut self) -> Self {
        self.unsigned_content = None;
        self
    }

    #[must_use]
    pub fn filter(&self, filter_mask: FilterMask) -> Self {
        if self.filter_mask == filter_mask {
            self.clone()
        } else {
            Self {
                link: self.link.clone(),
                signature: self.signature.clone(),
                signed_body: self.signed_body.clone(),
                unsigned_content: self.unsigned_content.clone(),
                filter_mask,
            }
        }
    }

    #[must_use]
    pub fn filter_by_bool(&self, filtered: bool) -> Self {
        self.filter(if filtered {
            self.filter_mask.clone()
        } else {
            FilterMask::PassThrough
        })
    }

    #[must_use]
    pub fn remove_signature(&self) -> Self {
        let body = SignedMessageBody::unsigned(self.signed_content().to_string());
        let link = SignedMessageLink::unsigned(self.sender());
        Self {
            link,
            signature: None,
            signed_body: body,
            unsigned_content: self.unsigned_content.clone(),
            filter_mask: self.filter_mask.clone(),
        }
    }

    #[must_use]
    pub fn signed_content(&self) -> &str {
        &self.signed_body.content
    }

    #[must_use]
    pub fn decorated_content(&self) -> TextComponent {
        self.unsigned_content
            .clone()
            .unwrap_or_else(|| TextComponent::text(self.signed_content().to_string()))
    }

    #[must_use]
    pub const fn timestamp(&self) -> i64 {
        self.signed_body.time_stamp
    }

    #[must_use]
    pub const fn salt(&self) -> i64 {
        self.signed_body.salt
    }

    #[must_use]
    pub const fn sender(&self) -> Uuid {
        self.link.sender
    }

    #[must_use]
    pub fn is_system(&self) -> bool {
        self.sender() == Self::SYSTEM_SENDER
    }

    #[must_use]
    pub const fn has_signature(&self) -> bool {
        self.signature.is_some()
    }

    #[must_use]
    pub fn has_signature_from(&self, profile_id: &Uuid) -> bool {
        self.has_signature() && self.sender() == *profile_id
    }

    #[must_use]
    pub const fn is_fully_filtered(&self) -> bool {
        self.filter_mask.is_fully_filtered()
    }
}

/// Outgoing chat message abstraction sending either disguised system chat or player-signed chat.
#[derive(Clone, Debug)]
pub enum OutgoingChatMessage {
    Disguised { content: TextComponent },
    Player { message: PlayerChatMessage },
}

impl OutgoingChatMessage {
    #[must_use]
    pub fn create(message: PlayerChatMessage) -> Self {
        if message.is_system() {
            Self::Disguised {
                content: message.decorated_content(),
            }
        } else {
            Self::Player { message }
        }
    }

    #[must_use]
    pub fn content(&self) -> TextComponent {
        match self {
            Self::Disguised { content } => content.clone(),
            Self::Player { message } => message.decorated_content(),
        }
    }

    pub fn send_to_player(
        &self,
        player: &Arc<Player>,
        filtered: bool,
        chat_type: VarInt,
        sender_name: &TextComponent,
        target_name: Option<&TextComponent>,
    ) {
        match self {
            Self::Disguised { content } => {
                let je_packet =
                    CDisguisedChatMessage::new(content, chat_type, sender_name, target_name);
                let be_packet =
                    SText::new(content.clone().get_text(), sender_name.clone().get_text());
                player.try_enqueue_packet_editioned(&je_packet, &be_packet);
            }
            Self::Player { message } => {
                let message = message.filter_by_bool(filtered);
                if !message.is_fully_filtered() {
                    PendingChat {
                        message,
                        chat_type,
                        sender_name: sender_name.clone(),
                        target_name: target_name.cloned(),
                    }
                    .send(player);
                }
            }
        }
    }
}

pub(crate) struct PendingChat {
    message: PlayerChatMessage,
    chat_type: VarInt,
    sender_name: TextComponent,
    target_name: Option<TextComponent>,
}

impl PendingChat {
    fn send(mut self, player: &Arc<Player>) {
        let lock_cache = || {
            player
                .signature_cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        let mut cache = lock_cache();
        // Packet hooks can send more chat. Only the first caller drains this viewer's queue,
        // and it releases the cache lock before invoking any plugin.
        if let Some(queue) = &mut cache.pending_chat {
            queue.push_back(self);
            return;
        }
        cache.pending_chat = Some(VecDeque::new());

        loop {
            let index = cache.next_chat_index;
            let history = &self.message.signed_body.last_seen;
            let packed = cache.pack_signatures(history);
            drop(cache);

            let queued = self.try_queue(player, index, packed);
            cache = lock_cache();
            if queued {
                cache.next_chat_index = index.wrapping_add(1);
                if let Some(signature) = &self.message.signature {
                    cache.add_seen_signature(signature, history);
                    cache.last_seen_validator.add_pending(signature);
                    if cache.last_seen_validator.tracked_messages_count() > 4096 {
                        drop(cache);
                        player.kick(
                            crate::net::DisconnectReason::Kicked,
                            &TextComponent::translate_cross(
                                pumpkin_data::translation::java::MULTIPLAYER_DISCONNECT_TOO_MANY_PENDING_CHATS,
                                pumpkin_data::translation::java::MULTIPLAYER_DISCONNECT_TOO_MANY_PENDING_CHATS,
                                [],
                            ),
                        );
                        cache = lock_cache();
                    }
                }
            }

            let Some(next) = cache.pending_chat.as_mut().and_then(VecDeque::pop_front) else {
                cache.pending_chat = None;
                return;
            };
            self = next;
        }
    }

    fn try_queue(&self, player: &Player, index: i32, packed: Box<[PreviousMessage]>) -> bool {
        let message = &self.message;
        let je_packet = CPlayerChatMessage::new(
            VarInt(index),
            message.sender(),
            VarInt(message.link.index),
            message.signature.clone(),
            message.signed_content().into(),
            message.timestamp(),
            message.salt(),
            packed,
            message.unsigned_content.clone(),
            message.filter_mask.to_filter_type(),
            self.chat_type,
            self.sender_name.clone(),
            self.target_name.clone(),
        );
        let be_packet = SText::new(
            message.decorated_content().get_text(),
            self.sender_name.clone().get_text(),
        );

        player
            .client
            .try_queue_packet_editioned(&je_packet, &be_packet)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Arc, Duration, OutgoingChatMessage, Player, PlayerChatMessage, TextComponent, Uuid,
    };
    use crate::{
        entity::ai::test_support,
        plugin::{
            BoxFuture, EventRwHandler, api::events::EventPriority, server::packet::PacketSentEvent,
        },
        server::Server,
    };
    use pumpkin_data::{dimension::Dimension, packet::clientbound::play};
    use pumpkin_protocol::{
        java::packet_decoder::TCPNetworkDecoder,
        ser::{NetworkReadExt, NetworkReadSliceExt},
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn send(viewer: &Arc<Player>, signature: u8) {
        let message = PlayerChatMessage {
            signature: Some(Box::new([signature; 256])),
            ..PlayerChatMessage::unsigned(Uuid::new_v4(), "Hello".into())
        };
        OutgoingChatMessage::create(message).send_to_player(
            viewer,
            false,
            1.into(),
            &TextComponent::empty(),
            None,
        );
    }

    struct Interleave(AtomicUsize);

    impl EventRwHandler<PacketSentEvent> for Interleave {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut PacketSentEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                if event.packet_id != play::PLAYER_CHAT.0 {
                    return;
                }
                match self.0.fetch_add(1, Ordering::Relaxed) {
                    // Start another send while the first packet is still in the plugin hook.
                    0 => std::thread::scope(|scope| {
                        scope.spawn(|| send(&event.player, 2));
                    }),
                    2 => event.cancelled = true,
                    _ => {}
                }
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn secure_chat_indexes_only_queued_packets_in_wire_order()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (viewer, peer) = test_support::java_sound_recipient(&server, &world, "Viewer")?;
        server.plugin_manager.register_blocking(
            Arc::new(Interleave(AtomicUsize::new(0))),
            EventPriority::Normal,
            None,
        );

        send(&viewer, 1);
        send(&viewer, 3);
        send(&viewer, 4);

        let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
        let mut received = Vec::new();
        for _ in 0..3 {
            let packet =
                tokio::time::timeout(Duration::from_secs(5), decoder.get_raw_packet()).await??;
            assert_eq!(packet.id, play::PLAYER_CHAT.0);
            let mut data = packet.payload.as_ref();
            let index = data.get_var_int()?.0;
            data.get_uuid()?;
            data.get_var_int()?;
            assert!(data.get_bool()?);
            received.push((index, data.read_slice_borrowed(256)?[0]));
        }
        assert_eq!(received, [(0, 1), (1, 2), (2, 4)]);
        assert_eq!(
            viewer
                .signature_cache
                .lock()
                .unwrap()
                .last_seen
                .as_ref()
                .len(),
            3
        );
        server.shutdown().await;
        Ok(())
    }
}
