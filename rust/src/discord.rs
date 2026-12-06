//! Bot-wide Discord state and helpers for answering interactions.

use crate::util::{COLOR, Result};
use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, Mutex, OnceLock},
};
use twilight_http::{Client, client::InteractionClient};
use twilight_model::{
    application::{
        command::{CommandOptionChoice, CommandOptionChoiceValue},
        interaction::{
            Interaction, InteractionData,
            application_command::{CommandData, CommandOptionValue},
        },
    },
    channel::message::{
        Component, Embed, MessageFlags,
        component::{ActionRow, Button, ButtonStyle},
        embed::{EmbedAuthor, EmbedField, EmbedThumbnail},
    },
    guild::Emoji,
    http::interaction::{InteractionResponse, InteractionResponseData, InteractionResponseType},
    id::{
        Id,
        marker::{ApplicationMarker, GuildMarker, UserMarker},
    },
    user::User,
};

pub struct Bot {
    pub http: Client,
    pub token: String,
    pub home_guild: Id<GuildMarker>,
    pub app_id: OnceLock<Id<ApplicationMarker>>,
    pub user_id: OnceLock<Id<UserMarker>>,
}

static BOT: OnceLock<Bot> = OnceLock::new();

pub fn init(token: String, home_guild: Id<GuildMarker>) {
    let http = Client::new(token.clone());
    let _ = BOT.set(Bot { http, token, home_guild, app_id: OnceLock::new(), user_id: OnceLock::new() });
}

pub fn bot() -> &'static Bot {
    BOT.get().expect("discord::init not called")
}

impl Bot {
    pub fn interaction(&self) -> InteractionClient<'_> {
        self.http.interaction(*self.app_id.get().expect("not ready"))
    }

    pub fn me(&self) -> u64 {
        self.user_id.get().map_or(0, |id| id.get())
    }
}

// ---------------------------------------------------------------------------
// The little that's cached: custom emoji names and which users are bots

struct EmojiInfo {
    id: u64,
    name: String,
    animated: bool,
}

/// guild id → its custom emojis
static EMOJIS: LazyLock<Mutex<HashMap<u64, Vec<EmojiInfo>>>> = LazyLock::new(Default::default);
/// Users known to be bots, so reactions to their messages can be ignored
static BOTS: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(Default::default);

pub fn set_guild_emojis(guild: Id<GuildMarker>, emojis: &[Emoji]) {
    let list = emojis
        .iter()
        .map(|e| EmojiInfo { id: e.id.get(), name: e.name.clone(), animated: e.animated })
        .collect();
    EMOJIS.lock().unwrap().insert(guild.get(), list);
}

fn mention(e: &EmojiInfo) -> String {
    format!("<{}:{}:{}>", if e.animated { "a" } else { "" }, e.name, e.id)
}

/// `<:name:id>` for an emoji from any server the bot is in, if it can see it.
pub fn emoji_by_id(id: u64) -> Option<String> {
    EMOJIS.lock().unwrap().values().flatten().find(|e| e.id == id).map(mention)
}

/// `<:name:id>` for a server's emoji with this name. Always the static form,
/// like the JS bot.
pub fn guild_emoji_by_name(guild: u64, name: &str) -> Option<String> {
    let emojis = EMOJIS.lock().unwrap();
    emojis.get(&guild)?.iter().find(|e| e.name == name).map(|e| format!("<:{}:{}>", e.name, e.id))
}

pub fn note_user(user: &User) {
    if user.bot {
        BOTS.lock().unwrap().insert(user.id.get());
    }
}

pub fn is_known_bot(id: u64) -> bool {
    BOTS.lock().unwrap().contains(&id)
}

/// Pages through every member of a server, keeping only what `keep` returns.
pub async fn fetch_members<T>(guild: Id<GuildMarker>, mut keep: impl FnMut(&twilight_model::guild::Member) -> Option<T>) -> Result<Vec<T>> {
    let mut out = Vec::new();
    let mut after = None;
    loop {
        let mut req = bot().http.guild_members(guild).limit(1000);
        if let Some(after) = after {
            req = req.after(after);
        }
        let page = req.await?.models().await?;
        for member in &page {
            note_user(&member.user);
            if let Some(item) = keep(member) {
                out.push(item);
            }
        }
        if page.len() < 1000 {
            return Ok(out);
        }
        after = page.last().map(|m| m.user.id);
    }
}

/// discord.js's user.tag: "name" for new usernames, "name#1234" for old ones.
pub fn user_tag(user: &User) -> String {
    if user.discriminator == 0 { user.name.clone() } else { format!("{}#{:04}", user.name, user.discriminator) }
}

/// discord.js's user.displayAvatarURL()
pub fn avatar_url(user: &User) -> String {
    match &user.avatar {
        Some(hash) => {
            let ext = if hash.is_animated() { "gif" } else { "webp" };
            format!("https://cdn.discordapp.com/avatars/{}/{hash}.{ext}", user.id)
        }
        None => {
            let index = if user.discriminator == 0 { (user.id.get() >> 22) % 6 } else { u64::from(user.discriminator) % 5 };
            format!("https://cdn.discordapp.com/embed/avatars/{index}.png")
        }
    }
}

/// discord.js's escapeMarkdown with its default options.
pub fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(ch, '\\' | '*' | '_' | '~' | '`' | '|') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

// ---------------------------------------------------------------------------
// Embeds and buttons

pub struct EmbedBuilder(Embed);

pub fn embed() -> EmbedBuilder {
    EmbedBuilder(Embed {
        author: None,
        color: Some(COLOR),
        description: None,
        fields: Vec::new(),
        flags: None,
        footer: None,
        image: None,
        kind: "rich".to_owned(),
        provider: None,
        thumbnail: None,
        timestamp: None,
        title: None,
        url: None,
        video: None,
    })
}

impl EmbedBuilder {
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.0.title = Some(title.into());
        self
    }

    /// Empty text means no description, like setDescription(null)
    pub fn description(mut self, text: impl Into<String>) -> Self {
        let text = text.into();
        self.0.description = (!text.is_empty()).then_some(text);
        self
    }

    pub fn url(mut self, url: impl Into<String>) -> Self {
        self.0.url = Some(url.into());
        self
    }

    pub fn author(mut self, name: impl Into<String>) -> Self {
        self.0.author = Some(EmbedAuthor { icon_url: None, name: name.into(), proxy_icon_url: None, url: None });
        self
    }

    pub fn thumbnail(mut self, url: impl Into<String>) -> Self {
        self.0.thumbnail = Some(EmbedThumbnail { height: None, proxy_url: None, url: url.into(), width: None });
        self
    }

    pub fn field(mut self, name: impl Into<String>, value: impl Into<String>, inline: bool) -> Self {
        self.0.fields.push(EmbedField { inline, name: name.into(), value: value.into() });
        self
    }

    pub fn build(self) -> Embed {
        self.0
    }
}

pub fn button(custom_id: String, label: &str, style: ButtonStyle, disabled: bool) -> Component {
    Component::Button(Button {
        custom_id: Some(custom_id),
        disabled,
        emoji: None,
        id: None,
        label: Some(label.to_owned()),
        sku_id: None,
        style,
        url: None,
    })
}

pub fn row(components: Vec<Component>) -> Component {
    Component::ActionRow(ActionRow { components, id: None })
}

// ---------------------------------------------------------------------------
// Interactions

pub struct Ctx {
    pub interaction: Interaction,
    /// Whether an initial response (reply or defer) has been sent
    pub responded: bool,
}

impl Ctx {
    pub fn new(interaction: Interaction) -> Self {
        Self { interaction, responded: false }
    }

    pub fn command(&self) -> Option<&CommandData> {
        match &self.interaction.data {
            Some(InteractionData::ApplicationCommand(data)) => Some(data),
            _ => None,
        }
    }

    fn option(&self, name: &str) -> Option<&CommandOptionValue> {
        self.command()?.options.iter().find(|o| o.name == name).map(|o| &o.value)
    }

    pub fn opt_str(&self, name: &str) -> Option<&str> {
        match self.option(name)? {
            CommandOptionValue::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn opt_bool(&self, name: &str) -> Option<bool> {
        match self.option(name)? {
            CommandOptionValue::Boolean(b) => Some(*b),
            _ => None,
        }
    }

    /// The user picked for a user option, from the interaction's resolved data,
    /// with their server nickname if they have one.
    pub fn opt_user(&self, name: &str) -> Option<(&User, Option<&str>)> {
        let CommandOptionValue::User(id) = self.option(name)? else { return None };
        let resolved = self.command()?.resolved.as_ref()?;
        let user = resolved.users.get(id)?;
        let nick = resolved.members.get(id).and_then(|m| m.nick.as_deref());
        Some((user, nick))
    }

    /// The value typed so far in the option being autocompleted.
    pub fn focused(&self) -> &str {
        self.command()
            .and_then(|c| {
                c.options.iter().find_map(|o| match &o.value {
                    CommandOptionValue::Focused(value, _) => Some(value.as_str()),
                    _ => None,
                })
            })
            .unwrap_or("")
    }

    pub fn channel_name(&self) -> Option<&str> {
        self.interaction.channel.as_ref()?.name.as_deref()
    }

    pub fn guild_id(&self) -> Option<u64> {
        self.interaction.guild_id.map(|id| id.get())
    }

    async fn respond(&mut self, kind: InteractionResponseType, data: Option<InteractionResponseData>) -> Result {
        let i = &self.interaction;
        bot().interaction().create_response(i.id, &i.token, &InteractionResponse { kind, data }).await?;
        self.responded = true;
        Ok(())
    }

    pub async fn defer(&mut self) -> Result {
        self.respond(InteractionResponseType::DeferredChannelMessageWithSource, None).await
    }

    /// For buttons: acknowledge without changing the message yet
    pub async fn defer_update(&mut self) -> Result {
        self.respond(InteractionResponseType::DeferredUpdateMessage, None).await
    }

    pub async fn reply_embeds(&mut self, embeds: Vec<Embed>) -> Result {
        let data = InteractionResponseData { embeds: Some(embeds), ..Default::default() };
        self.respond(InteractionResponseType::ChannelMessageWithSource, Some(data)).await
    }

    pub async fn reply_ephemeral(&mut self, content: &str) -> Result {
        let data = InteractionResponseData {
            content: Some(content.to_owned()),
            flags: Some(MessageFlags::EPHEMERAL),
            ..Default::default()
        };
        self.respond(InteractionResponseType::ChannelMessageWithSource, Some(data)).await
    }

    pub async fn autocomplete(&mut self, choices: impl IntoIterator<Item = (String, String)>) -> Result {
        let choices = choices
            .into_iter()
            .map(|(name, value)| CommandOptionChoice {
                name,
                name_localizations: None,
                value: CommandOptionChoiceValue::String(value),
            })
            .collect();
        let data = InteractionResponseData { choices: Some(choices), ..Default::default() };
        self.respond(InteractionResponseType::ApplicationCommandAutocompleteResult, Some(data)).await
    }

    /// editReply('text')
    pub async fn edit_text(&self, content: &str) -> Result {
        bot().interaction().update_response(&self.interaction.token).content(Some(content)).await?;
        Ok(())
    }

    /// editReply({ embeds, components })
    pub async fn edit(&self, embeds: &[Embed], components: Option<&[Component]>) -> Result {
        let client = bot().interaction();
        let mut req = client.update_response(&self.interaction.token).embeds(Some(embeds));
        if let Some(components) = components {
            req = req.components(Some(components));
        }
        req.await?;
        Ok(())
    }

    /// Tells the user something went wrong, however far the command got.
    pub async fn report_error(&mut self) {
        const MSG: &str = "An error occurred.";
        let _ = if self.responded {
            bot()
                .interaction()
                .create_followup(&self.interaction.token)
                .content(MSG)
                .flags(MessageFlags::EPHEMERAL)
                .await
                .map(drop)
                .map_err(Into::into)
        } else {
            self.reply_ephemeral(MSG).await
        };
    }
}
