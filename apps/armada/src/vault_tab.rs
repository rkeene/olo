//! The Vault tab: a project's Vault, which every agent of the project can read and use (Ben,
//! 2026-12-08: "the vault is just what is shared with agents (any agent)"), in one table:
//! what each item is called, its username, where it signs in, who added it and when. Added
//! by hand (Add Item…) or imported from a person's Passwords or 1Password; removed by a
//! person here, or by the agent that added it.

use super::*;

/// What the tab keeps between two drawings of it: worked out when the Vault changes
/// ([`ArmadaApp::vault_changed`]), not at each drawing (a measure of every item, a push from
/// the host).
pub struct VaultPane {
    items: ListModel,
    /// The item selected is to be brought into view at the next drawing (one just added,
    /// selected where it stands by name).
    reveal: bool,
    /// Each item's place (the host of its address) and when it was added, as the table says
    /// them, in the items' order.
    places: Vec<String>,
    added: Vec<String>,
    /// Who added each, in words that tell an agent from a person.
    bys: Vec<String>,
    /// How wide the short columns ask to be: as wide as the widest of what they hold.
    user_w: f32,
    place_w: f32,
    by_w: f32,
    added_w: f32,
}

impl VaultPane {
    /// The tab's main control: what takes the keyboard as it is shown.
    pub(crate) fn main_list(&self) -> &ListModel {
        &self.items
    }
}

impl Default for VaultPane {
    fn default() -> Self {
        VaultPane { items: ListModel::new(false), reveal: false, places: Vec::new(), added: Vec::new(), bys: Vec::new(), user_w: 90.0, place_w: 80.0, by_w: 80.0, added_w: 70.0 }
    }
}

/// Who uses what is put in a project's Vault, as its host says: the one source of every
/// sentence that says it (the empty Vault, the line under its heading, Add and Import, what
/// is said once an item is in, the Screens tab, Fill Password…'s tip and its sheet). An older host's Vault
/// is still its lead's: an item added there is the lead's alone, and this app has no way to
/// share it, so "every agent" there had a person wait for a builder that never got it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VaultReach {
    /// Every agent of the project: a host since a project's Vault became all of its agents'.
    Project,
    /// Its lead alone until the host is set up again: an older host.
    Lead,
    /// Not known yet (no project's Vault has come): nothing is said of who uses it.
    Unknown,
}

impl VaultReach {
    /// As the host's word on a project's Vault says (a daemon since says
    /// `shared_with_project`; an older one says nothing of it).
    pub(crate) fn of(vault: &VaultSnapshot) -> Self {
        match (vault.shared_with_project, vault.tree_id.is_empty()) {
            (true, _) => Self::Project,
            (false, false) => Self::Lead,
            (false, true) => Self::Unknown,
        }
    }

    /// Under "The Vault Is Empty".
    pub(crate) fn empty(self) -> &'static str {
        match self {
            Self::Project => olo_kit::tr!("What you put here, every agent of this project can read and use."),
            Self::Lead => olo_kit::tr!("What you put here, only this project’s lead can use until this host is set up again."),
            Self::Unknown => olo_kit::tr!("Passwords and SSH keys you put here are kept for this project."),
        }
    }

    /// Under the heading of a Vault with items, where no notice says it.
    pub(crate) fn listed(self) -> Option<&'static str> {
        (self == Self::Project).then_some(olo_kit::tr!("Every agent of this project can read and use what is here."))
    }

    /// At the top of Add to the Vault, said before anything is typed.
    pub(crate) fn adding(self) -> Option<&'static str> {
        match self {
            Self::Project => Some(olo_kit::tr!("Every agent of this project can read and use what you add here.")),
            Self::Lead => Some(olo_kit::tr!("Only this project’s lead can use what you add here, until this host is set up again.")),
            Self::Unknown => None,
        }
    }

    /// At the top of Import into the Vault, said before anything is chosen.
    pub(crate) fn importing(self) -> &'static str {
        match self {
            Self::Project => olo_kit::tr!("Every agent of this project can read and use what you import here. It stays in your password store as it is."),
            Self::Lead => olo_kit::tr!("Only this project’s lead can use what you import here, until this host is set up again. It stays in your password store as it is."),
            Self::Unknown => olo_kit::tr!("What you import here stays in your password store as it is."),
        }
    }

    /// Said once `title` is in (`imported` from a password store, or added by hand): whole
    /// sentences, each through the words layer.
    pub(crate) fn landed(self, title: &str, imported: bool) -> String {
        match (self, imported) {
            (Self::Project, true) => olo_kit::tr!("Imported “{}” into the Vault: every agent of this project can use it.", title),
            (Self::Project, false) => olo_kit::tr!("Added “{}” to the Vault: every agent of this project can use it.", title),
            (Self::Lead, true) => olo_kit::tr!("Imported “{}” into the Vault: only this project’s lead can use it until this host is set up again.", title),
            (Self::Lead, false) => olo_kit::tr!("Added “{}” to the Vault: only this project’s lead can use it until this host is set up again.", title),
            (Self::Unknown, true) => olo_kit::tr!("Imported “{}” into the Vault.", title),
            (Self::Unknown, false) => olo_kit::tr!("Added “{}” to the Vault.", title),
        }
    }

    /// The Screens tab's word on where a screen's passwords come from.
    pub(crate) fn screens(self) -> &'static str {
        match self {
            Self::Project => olo_kit::tr!("Every agent’s screens have every item in its project’s Vault."),
            Self::Lead => olo_kit::tr!("On this host a lead’s screens have every item in its project’s Vault, and another agent’s only what its lead shares with it, until the host is set up again."),
            Self::Unknown => olo_kit::tr!("An agent’s screens are filled from its project’s Vault."),
        }
    }

    /// Where Fill Password…'s sheet types from, as the screen's project's Vault came for it.
    pub(crate) fn filling(self) -> &'static str {
        match self {
            Self::Project => olo_kit::tr!("From this project’s Vault, which every agent of it can use."),
            Self::Lead => olo_kit::tr!("From this project’s Vault as this older host gives it: every item to its lead’s screens, and to another agent’s only what the lead shares with it."),
            Self::Unknown => olo_kit::tr!("From this project’s Vault."),
        }
    }

    /// Fill Password…'s tip for an agent's screen, its project's Vault empty.
    pub(crate) fn nothing_to_fill(self) -> &'static str {
        match self {
            Self::Lead => olo_kit::tr!("This project’s Vault has no password to type yet. On this host only its lead’s screens are filled from what you add, until the host is set up again."),
            Self::Project | Self::Unknown => olo_kit::tr!("This project’s Vault has no password to type yet: add one in the Vault tab."),
        }
    }
}

/// The least room an item's title is given before a short column goes: an ordinary title's.
const TITLE_ROOM: f32 = 160.0;

impl VaultPane {
    /// The item selected is brought into view when the tab is next drawn.
    pub(crate) fn show_selected(&mut self) {
        self.reveal = true;
    }
}

/// Whether `item` is an SSH key (to sign with, never typed): of that kind, or holding nothing
/// but a private key and what is said of it.
pub(crate) fn is_ssh_key(item: &olo_armada_proto::VaultItemSummary) -> bool {
    matches!(item.category.to_ascii_uppercase().replace([' ', '-'], "_").as_str(), "SSH_KEY" | "SSHKEY")
        || (item.field_keys.iter().any(|k| k == "private_key") && item.field_keys.iter().all(|k| matches!(k.as_str(), "private_key" | "public_key" | "fingerprint" | "key_type" | "notesPlain")))
}

/// What removing `item` does, as Remove's question says it: what it can do (no agent reads
/// it or signs with it any more), and what it can't (a password an agent read, it may keep).
pub(crate) fn removal_said(item: &olo_armada_proto::VaultItemSummary) -> &'static str {
    if item.source_op_ref.is_some() {
        "Agents stop being able to read it from the Vault, and an SSH key in it stops signing. An agent that has already read a password may still have it: change it where it is used. It stays in the password store it was imported from."
    } else {
        "Agents stop being able to read it from the Vault, and an SSH key in it stops signing. An agent that has already read a password may still have it: change it where it is used."
    }
}

/// Where `url` signs in, as the table says it: its host ("https://staging.example.com/login"
/// → "staging.example.com").
fn place_of(url: &str) -> String {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.rsplit_once('@').map_or(host, |(_, host)| host).to_owned()
}

impl ArmadaApp {
    /// The Vault changed (the host's word on it, or an item just added): its items by name,
    /// what the table says of each, and the widths its short columns ask.
    pub(crate) fn vault_changed(&mut self) {
        crate::vault_by_name(&mut self.vault.items);
        let now = olo_kit::when::now();
        let h24 = olo_kit::when::twenty_four_hour();
        let pane = &mut self.vault_pane;
        pane.places = self.vault.items.iter().map(|i| i.url.as_deref().map(place_of).unwrap_or_default()).collect();
        pane.added = self.vault.items.iter().map(|i| olo_kit::when::short(i.created_at / 1000, now, h24)).collect();
        // (Who added each, an agent told from a person, whom it may be named as: "agent
        // b-api", the word first, so a name cut short in a narrow column still says it.)
        pane.bys = self.vault.items.iter().map(|i| if i.added_by_agent { olo_kit::tr!("agent {}", i.created_by) } else { i.created_by.clone() }).collect();
        let wide = |text: &str| f32::from(style::text_width(SharedString::from(text.to_owned()), style::PLAIN_SIZE, style::ui_font(FontWeight::NORMAL)));
        let widest = |texts: &mut dyn Iterator<Item = &str>| texts.map(wide).fold(0.0_f32, f32::max);
        let users = widest(&mut self.vault.items.iter().filter_map(|i| i.username.as_deref()));
        let bys = widest(&mut pane.bys.iter().map(String::as_str));
        pane.user_w = (users + 14.0).ceil().clamp(90.0, 180.0);
        pane.place_w = (widest(&mut pane.places.iter().map(String::as_str)) + 14.0).ceil().clamp(80.0, 180.0);
        pane.by_w = (bys + 14.0).ceil().clamp(80.0, 160.0);
        pane.added_w = (widest(&mut pane.added.iter().map(String::as_str)) + 14.0).ceil().clamp(70.0, 110.0);
    }

    /// The table's selection is made to say what is selected (by id), as the table is
    /// ordered now.
    fn sync_vault_selection(&self) {
        let row = self.selected_vault_item.as_deref().and_then(|id| self.vault.items.iter().position(|i| i.item_id == id));
        let list = &self.vault_pane.items;
        if list.selected_row() != row {
            match row {
                Some(row) => list.select_row(row),
                None => {
                    let mut state = list.state_mut();
                    state.selected.clear();
                    state.anchor = None;
                    state.cursor = None;
                }
            }
        }
    }

    /// The table's selection changed.
    pub(crate) fn vault_picked(&mut self, cx: &mut Cx<Self>) {
        let row = self.vault_pane.items.selected_row();
        self.selected_vault_item = row.and_then(|r| self.vault.items.get(r).map(|i| i.item_id.clone()));
        cx.invalidate();
    }

    /// A row's own menu: what the foot's buttons do for it, there too where the window is
    /// too narrow for them.
    pub(crate) fn vault_context(&mut self, row: usize, at: olo_kit::Point<olo_kit::Pixels>, cx: &mut Cx<Self>) {
        let Some(item) = self.vault.items.get(self.vault_pane.items.app_row(row)) else { return };
        self.selected_vault_item = Some(item.item_id.clone());
        let idle = self.pending_confirm.is_none() && self.sheet == InlineSheet::None;
        let menu = Menu::new("Item").item("Remove Item…", "remove").enabled(idle);
        let view = cx.view_ref();
        olo_kit::menu::context_menu(cx, menu, at, move |command, wcx| {
            if command == "remove" {
                view.send(wcx, Msg::RemoveSelectedVaultItem);
            }
        });
        cx.invalidate();
    }

    /// Where the update that shared the Vault with every agent is said, as this person closed
    /// it: by host, project and the update's time.
    pub(crate) fn vault_notice_key(&self) -> Option<String> {
        let became = self.vault.became_shared.as_ref()?;
        Some(format!("{}\n{}\n{}", self.connected_host_id.as_deref().unwrap_or_default(), self.vault.tree_id, became.at))
    }

    /// What the update that shared the Vault changed, as its notice says it: when, and how
    /// many items only the lead could use before (the SSH keys among them apart: every agent
    /// now signs with them).
    fn vault_became_shared_said(became: &olo_armada_proto::BecameShared) -> String {
        let h24 = olo_kit::when::twenty_four_hour();
        let when = olo_kit::when::day_at(became.at / 1000, olo_kit::when::now(), h24);
        let items = olo_kit::words::count(u64::from(became.items), "1 item", "{n} items");
        match (became.items, became.keys) {
            (0, _) => olo_kit::tr!("Since this host was updated {}, every agent of this project can use what is here.", when),
            (_, 0) => olo_kit::tr!("Since this host was updated {}, every agent of this project can use what is here: {} only its lead could use before.", when, items),
            (1, _) => olo_kit::tr!("Since this host was updated {}, every agent of this project can use what is here: 1 item only its lead could use before, an SSH key every agent can now sign in with.", when),
            (_, keys) => {
                let keys = olo_kit::words::count(u64::from(keys), "1 of them an SSH key", "{n} of them SSH keys");
                olo_kit::tr!("Since this host was updated {}, every agent of this project can use what is here: {} only its lead could use before, {} every agent can now sign in with.", when, items, keys)
            }
        }
    }

    /// The notices over the table: an older host's (its Vault is still its lead's), or the
    /// update's, until this person closes it.
    fn vault_notice(&self, cx: &mut Cx<Self>) -> Option<Element> {
        let p = theme::palette();
        if VaultReach::of(&self.vault) == VaultReach::Lead {
            let said = "This host runs an older Olo Agent Armada: there, other agents of a project use only what its lead shares with them. Set the host up again to update it and share its Vault with every agent.";
            let actions = button_row().child(Button::new("Set Up This Host Again…").on_click(cx.msg(Msg::UpdateHost)));
            return Some(beos_alert_card("vault-older-host", "warning", WARNING_AMBER, "This Host’s Vault Is Its Lead’s", vec![StringView::new(said).small(true).dim(true).wrap(true).into_element()], actions));
        }
        let became = self.vault.became_shared.as_ref()?;
        let key = self.vault_notice_key()?;
        if self.config.vault_notices_closed.contains(&key) {
            return None;
        }
        let said = Self::vault_became_shared_said(became);
        let actions = button_row().child(Button::new("Close").on_click(cx.msg(Msg::CloseVaultNotice)));
        Some(beos_alert_card(
            "vault-became-shared",
            "info",
            p.keyboard_navigation,
            "Every Agent of This Project Can Use Its Vault",
            vec![StringView::new(said).small(true).dim(true).wrap(true).into_element()],
            actions,
        ))
    }

    pub(crate) fn build_vault_tab(&mut self, cx: &mut Cx<Self>, avail_w: f32, avail_h: f32) -> Element {
        let has_project = self.active_tree.is_some();
        let can_add = self.conn.is_some() && has_project;

        // The columns: the title has the room first; the short columns are as wide as what
        // they hold asks, each going whole where there isn't room for it (where it signs in
        // first, then when it was added, then who added it, then its username).
        let table_w = avail_w - self.page_insets() - 4.0 - olo_kit::widgets::SCROLL_BAR;
        let pane = &self.vault_pane;
        // (Kept in the order they are shown; dropped in the order named. Each as wide as its
        // title in the person's language too before the title's room is worked out: German's
        // "Hinzugefügt von" and "Hinzugefügt" grew after, and the last went out of the well.)
        let mut short: Vec<(&'static str, Column)> =
            [("Username", pane.user_w), ("For", pane.place_w), ("Added By", pane.by_w), ("Added", pane.added_w)]
                .into_iter()
                // ("For" in English, as a string the kit doesn't look up: the catalogs' "For" is a
                // duration in six languages, and this column says the site a login is for.)
                .map(|(name, w)| (name, Column::new(if name == "For" { SharedString::from(name.to_string()) } else { SharedString::from(name) }, w).fits_title()))
                .collect();
        for drop in ["For", "Added", "Added By", "Username"] {
            if TITLE_ROOM + short.iter().map(|c| c.1.width).sum::<f32>() <= table_w {
                break;
            }
            short.retain(|c| c.0 != drop);
        }
        let shown: Vec<&'static str> = short.iter().map(|c| c.0).collect();
        // (Its rows in the order the person sorted them, the item chosen kept by its id; then
        // its selection made to say so, in that order.)
        let titles: Vec<&'static str> = std::iter::once("Title").chain(shown.iter().copied()).collect();
        let items = &self.vault.items;
        self.sorted(cx, "vault-items", &self.vault_pane.items, &titles, items.len(), |row, title| match title {
            "Title" => sort_text(&items[row].title),
            "Username" => sort_text(items[row].username.as_deref().unwrap_or_default()),
            "For" => sort_text(self.vault_pane.places.get(row).map_or("", String::as_str)),
            "Added By" => sort_text(self.vault_pane.bys.get(row).map_or("", String::as_str)),
            _ => SortKey::Time(items[row].created_at),
        });
        self.sync_vault_selection();
        if std::mem::take(&mut self.vault_pane.reveal)
            && let Some(shown) = self.selected_vault_item.as_ref().and_then(|id| self.vault.items.iter().position(|i| &i.item_id == id)).and_then(|row| self.vault_pane.items.shown_row(row))
        {
            self.vault_pane.items.reveal(cx, shown);
        }
        let title_w = (table_w - short.iter().map(|c| c.1.width).sum::<f32>()).max(90.0);
        let mut cols = vec![Column::new("Title", title_w)];
        cols.extend(short.into_iter().map(|(_, column)| column));
        let table = ColumnListView::new(cx, "vault-items", &self.vault_pane.items, cols, self.vault.items.len(), move |this: &Self, cell: &mut Cell, g: &mut Painter| {
            let row = this.vault_pane.items.app_row(cell.row);
            let Some(item) = this.vault.items.get(row) else { return };
            let p = theme::palette();
            let quiet = if cell.selected { cell.text_color } else { style::secondary_text(&p) };
            let or_none = |text: &str| if text.trim().is_empty() { "—".to_owned() } else { text.to_owned() };
            let said = match cell.column.checked_sub(1).and_then(|c| shown.get(c)) {
                // (No key before each: every row had the same one, which says nothing.)
                None => return cell.text(g, item.title.clone()),
                Some(&"Username") => or_none(item.username.as_deref().unwrap_or_default()),
                Some(&"For") => or_none(this.vault_pane.places.get(row).map_or("", String::as_str)),
                Some(&"Added By") => or_none(this.vault_pane.bys.get(row).map_or("", String::as_str)),
                Some(_) => or_none(this.vault_pane.added.get(row).map_or("", String::as_str)),
            };
            cell.text_with(g, said, style::ui_font(FontWeight::NORMAL), quiet);
        })
        .type_select(|this: &Self, row| this.vault.items.get(this.vault_pane.items.app_row(row)).map(|i| SharedString::from(i.title.clone())).unwrap_or_default())
        .on_select(cx.msg(Msg::VaultPicked))
        .on_context(cx.msg_with(|(row, at): &(usize, olo_kit::Point<olo_kit::Pixels>)| Msg::VaultContext(*row, *at)));
        let table = sorts(table, cx, "vault-items", &self.vault_pane.items, &titles);
        let items: Element = if !has_project {
            armada_empty_well_for("passwords", "No Project Yet", "A Vault is a project’s. Launch a lead agent to make this host’s first project.", avail_h)
        } else if self.vault.items.is_empty() {
            armada_empty_well_for("passwords", "The Vault Is Empty", VaultReach::of(&self.vault).empty(), avail_h)
        } else {
            table.into_element()
        };

        // Its heading, beside the way back to the agents where a page has that in its head.
        // (No count over the empty well, which says it.)
        let count = if has_project && !self.vault.items.is_empty() { olo_kit::words::count(self.vault.items.len() as u64, "1 item", "{n} items") } else { String::new() };
        let mut heading = div().flex().flex_row().items_center().justify_between().w_full().flex_shrink_0().child(StringView::new("Vault").bold(true).height(m::LABEL_ROW));
        if !count.is_empty() {
            heading = heading.child(StringView::new(count).small(true).beside(style::PLAIN_SIZE).dim(true).height(m::LABEL_ROW));
        }
        let heading = if self.back_in_page() {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(m::TIGHT))
                .w_full()
                .flex_shrink_0()
                .child(ArrowButton::back("Show Agents").on_click(cx.msg(Msg::ShowSidebar)))
                .child(div().flex_1().min_w_0().child(heading))
                .into_element()
        } else {
            heading.into_element()
        };

        let mut page = div().size_full().flex().flex_col().gap(px(m::STACK)).child(heading);
        // (Whose it all is, said once: under the heading while there is anything in it and no
        // notice is shown. The update's notice says it; an older host's says otherwise, where
        // it would be false; the empty well says it in its own words. It stays while an alert
        // is open, the table giving the room, so nothing above it moves. In a window as short
        // as a horizontal third it gives way to the list, which kept a row and a half beside
        // it: the heading and the count stay.)
        let notice = self.vault_notice(cx);
        if let Some(said) = VaultReach::of(&self.vault).listed().filter(|_| !self.vault.items.is_empty() && notice.is_none() && avail_h >= 200.0) {
            page = page.child(StringView::new(said).small(true).dim(true).wrap(true));
        }
        if let Some(notice) = notice {
            page = page.child(notice);
        }
        page = page.child(div().flex_1().min_h_0().w_full().child(items));
        if let Some(alert) = self.build_confirm_alert_for_tab(MainTab::Vault, cx) {
            page = page.child(alert);
        }

        // The footer: put one in by hand or from a person's store, take one out; when it was
        // last asked, and asking again. (Each button whole or not there, the last to go
        // first: what goes is in the row's menu, and the app's.)
        let has_item = self.selected_vault_item.is_some() && !self.vault.items.is_empty();
        let idle = self.pending_confirm.is_none() && self.sheet == InlineSheet::None;
        let tip = |button: Button| if has_project { button } else { button.tip("A Vault is a project’s: launch a lead agent to make this host’s first project.") };
        let mut footer = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(m::TIGHT))
            .w_full()
            .flex_shrink_0()
            .child(tip(Button::new("Add Item…").default(has_project && self.vault.items.is_empty() && self.page_default()).enabled(can_add).on_click(cx.msg(Msg::OpenVaultAddDialog))));
        if avail_w >= 380.0 {
            footer = footer.child(tip(Button::new("Import from Passwords…").enabled(can_add).on_click(cx.msg(Msg::OpenVaultImportDialog))));
        }
        if avail_w >= 520.0 {
            footer = footer.child(Button::new("Remove Item…").enabled(has_item && idle).on_click(cx.msg(Msg::RemoveSelectedVaultItem)));
        }
        footer = footer.child(div().flex_1().min_w_0());
        if avail_w >= 820.0 {
            footer = footer.child(StringView::new(olo_kit::tr!("Updated {}", self.last_updated)).small(true).beside(style::PLAIN_SIZE).dim(true).height(m::LABEL_ROW));
        }
        if avail_w >= 700.0 {
            footer = footer.child(Button::new("Refresh").on_click(cx.listener(|this, _, cx| this.refresh_live(cx))));
        }
        page.child(footer).into_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::test_host::{ask, columns, folded_and_not};

    /// The Vault's columns are laid out for the page's own width, its tabs folded into their
    /// pop-up or not: a page as wide either way has the same columns, each as wide. (Fault:
    /// folded, no panel is round the page and it is told its own width, but the panel's 16
    /// points were taken off it all the same: the last column drew 16 points wider than
    /// given and the Title 16 narrower, and a short column went where it fitted: builder-6,
    /// folded-width.)
    #[test]
    fn the_vaults_columns_have_the_pages_width_folded_or_not() {
        let _lint = olo_kit::lint::Lint::new();
        let config = crate::config::ClientConfig { hosts: Vec::new(), active_host_id: None, ..Default::default() };
        let window = olo_kit::open_window(olo_kit::WindowOptions::new("Olo Agent Armada", 640.0, 680.0), move |cx| ArmadaApp::with_config(None, config, cx));
        let item = |id: &str, title: &str| serde_json::json!({ "item_id": id, "tree_id": "t", "title": title, "category": "login", "username": "sam", "created_by": "sam", "created_at": 0, "updated_at": 0 });
        let vault: VaultSnapshot = serde_json::from_value(serde_json::json!({ "tree_id": "t", "owner_handle": "", "items": [item("v1", "Stripe"), item("v2", "Staging database")] })).unwrap();
        ask(&window, move |app, cx| {
            app.connecting = true;
            app.active_tree = Some("t".into());
            app.vault = vault;
            app.vault_changed();
            app.tab = MainTab::Vault;
            cx.invalidate();
        });
        let (folded, unfolded) = folded_and_not(&window, |nodes| columns(nodes).iter().any(|(title, _)| title == "Title"));
        assert_eq!(columns(&folded), columns(&unfolded), "the Vault's columns folded, and unfolded in a page as wide");
        window.close();
    }
}
