use color_eyre::eyre::{Result, eyre};
use tokio::sync::mpsc;

use super::{App, database_for_driver};
use crate::{
  action::Action,
  cli::{Cli, Driver, connection_cli, connection_cli_from_draft},
  config::{ConnectionDraft, ConnectionString, persist_db_connection, persist_db_delete},
  database::Database,
  focus::Focus,
  keyring::{Password, save_password, try_get_password},
  popups::connection::ConnectionForm,
  tui,
};

pub(super) const BUSY_SWITCH_MESSAGE: &str = "A query is running. Abort it first.";
pub(super) const RAW_CONNECTION_MESSAGE: &str = "Use rainfrog edit for this connection.";
pub(super) const CONNECTED_TO_PREFIX: &str = "Connected to ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SwitchPreflight {
  NoOp,
  Busy,
  Ready,
}

#[derive(Debug)]
pub(super) enum PreparedSwitch {
  Ready { driver: Driver, cli: Cli },
  NeedPassword { name: String, username: String },
}

pub(super) struct PendingSwitch<'a> {
  pub driver: Driver,
  pub cli: Cli,
  pub name: String,
  pub persist_password: Option<&'a Password>,
}

#[derive(Debug)]
pub(super) enum PreparedTest {
  Ready { driver: Driver, cli: Cli, name: String },
  NeedPassword { name: String, username: String },
}

#[derive(Clone, Debug)]
pub(super) struct PendingConnectionForm {
  pub draft: ConnectionDraft,
  pub original_name: Option<String>,
}

impl App {
  fn restore_pending_connection_form(&mut self) {
    let Some(pending) = self.pending_connection_test.take() else {
      return;
    };
    self.set_popup(Box::new(ConnectionForm::with_original(
      pending.draft,
      pending.original_name,
      self.profile_names(),
      self.state.connection_name.clone(),
    )));
  }

  pub(super) fn dismiss_password_prompt(&mut self) {
    if self.pending_connection_test.is_some() {
      self.restore_pending_connection_form();
    } else {
      self.last_focused_component();
    }
  }

  pub(super) fn switch_preflight(&self, name: &str) -> SwitchPreflight {
    if self.state.connection_name.as_deref() == Some(name) {
      SwitchPreflight::NoOp
    } else if self.state.query_task_running {
      SwitchPreflight::Busy
    } else {
      SwitchPreflight::Ready
    }
  }

  pub(super) fn start_connection_switch(&mut self, name: &str) -> Option<PreparedSwitch> {
    match self.switch_preflight(name) {
      SwitchPreflight::NoOp => None,
      SwitchPreflight::Busy => {
        self.set_data_state(Some(Err(eyre!(BUSY_SWITCH_MESSAGE))), None);
        None
      },
      SwitchPreflight::Ready => match self.prepare_connection_switch(name) {
        Err(error) => {
          self.set_data_state(Some(Err(error)), None);
          None
        },
        Ok(prepared) => Some(prepared),
      },
    }
  }

  fn prepare_connection_switch(&self, name: &str) -> Result<PreparedSwitch> {
    let conn = self.config.db.get(name).ok_or_else(|| eyre!("Unknown connection '{name}'"))?;
    match &conn.connection {
      ConnectionString::Raw { .. } => {
        let (driver, cli) = connection_cli(&self.config, name, None)?;
        Ok(PreparedSwitch::Ready { driver, cli })
      },
      ConnectionString::Structured { details } => {
        match try_get_password(name, &details.username)? {
          Some(password) => {
            let (driver, cli) = connection_cli(&self.config, name, Some(&password))?;
            Ok(PreparedSwitch::Ready { driver, cli })
          },
          None => Ok(PreparedSwitch::NeedPassword {
            name: name.to_owned(),
            username: details.username.clone(),
          }),
        }
      },
    }
  }

  pub(super) fn overlay_message(&mut self, message: impl std::fmt::Display) {
    self.set_data_state(Some(Err(eyre!("{message}"))), None);
  }

  fn profile_names(&self) -> Vec<String> {
    let mut names: Vec<String> = self.config.db.keys().cloned().collect();
    names.sort();
    names
  }

  fn refresh_menu_config(&mut self) -> Result<()> {
    self.components.menu.register_config_handler(self.config.clone())
  }

  pub(super) fn open_new_connection(&mut self) {
    self.set_popup(Box::new(ConnectionForm::new(
      self.profile_names(),
      self.state.connection_name.clone(),
    )));
  }

  pub(super) fn open_edit_connection(&mut self) {
    let Some(name) = self.components.menu.focused_connection_name() else {
      return;
    };
    let Some(conn) = self.config.db.get(&name) else {
      self.overlay_message(format!("Unknown connection '{name}'"));
      return;
    };
    match ConnectionDraft::from_named(&name, conn) {
      Some(draft) => {
        self.set_popup(Box::new(ConnectionForm::edit(
          draft,
          self.profile_names(),
          self.state.connection_name.clone(),
        )));
      },
      None => self.overlay_message(RAW_CONNECTION_MESSAGE),
    }
  }

  pub(super) fn start_named_test(&mut self, name: &str) -> Option<PreparedTest> {
    self.pending_connection_test = None;
    let Some(conn) = self.config.db.get(name) else {
      self.overlay_message(format!("Unknown connection '{name}'"));
      return None;
    };
    match &conn.connection {
      ConnectionString::Raw { .. } => match connection_cli(&self.config, name, None) {
        Ok((driver, cli)) => Some(PreparedTest::Ready { driver, cli, name: name.to_owned() }),
        Err(error) => {
          self.overlay_message(error);
          None
        },
      },
      ConnectionString::Structured { details } => match try_get_password(name, &details.username) {
        Ok(Some(password)) => match connection_cli(&self.config, name, Some(&password)) {
          Ok((driver, cli)) => Some(PreparedTest::Ready { driver, cli, name: name.to_owned() }),
          Err(error) => {
            self.overlay_message(error);
            None
          },
        },
        Ok(None) => Some(PreparedTest::NeedPassword {
          name: name.to_owned(),
          username: details.username.clone(),
        }),
        Err(error) => {
          self.overlay_message(error);
          None
        },
      },
    }
  }

  pub(super) fn start_draft_test(
    &mut self,
    original_name: Option<String>,
    draft: ConnectionDraft,
  ) -> Option<PreparedTest> {
    self.pending_connection_test = None;
    match try_get_password(&draft.name, &draft.username) {
      Ok(Some(password)) => match connection_cli_from_draft(&draft, Some(&password)) {
        Ok((driver, cli)) => Some(PreparedTest::Ready { driver, cli, name: draft.name.clone() }),
        Err(error) => {
          self.overlay_message(error);
          None
        },
      },
      Ok(None) => {
        self.pending_connection_test =
          Some(PendingConnectionForm { original_name, draft: draft.clone() });
        Some(PreparedTest::NeedPassword { name: draft.name.clone(), username: draft.username })
      },
      Err(error) => {
        self.overlay_message(error);
        None
      },
    }
  }

  fn save_tested_password(&self, name: &str, username: &str, password: &Password) {
    if let Err(error) = save_password(name, username, password) {
      log::error!("could not save connection password: {error:#}");
    }
  }

  fn copy_password_on_rename(&self, original_name: Option<&str>, draft: &ConnectionDraft) {
    let Some(old_name) = original_name else {
      return;
    };
    let Some(old_conn) = self.config.db.get(old_name) else {
      return;
    };
    let ConnectionString::Structured { details } = &old_conn.connection else {
      return;
    };
    if old_name == draft.name && details.username == draft.username {
      return;
    }
    match try_get_password(old_name, &details.username) {
      Ok(Some(password)) => self.save_tested_password(&draft.name, &draft.username, &password),
      Ok(None) => {},
      Err(error) => log::error!("could not read connection password: {error:#}"),
    }
  }

  pub(super) fn save_connection_draft(
    &mut self,
    original_name: Option<String>,
    draft: ConnectionDraft,
  ) -> Result<()> {
    match persist_db_connection(original_name.as_deref(), &draft) {
      Err(error) => {
        self.overlay_message(error);
        self.set_popup(Box::new(ConnectionForm::with_original(
          draft,
          original_name,
          self.profile_names(),
          self.state.connection_name.clone(),
        )));
      },
      Ok(_) => {
        self.copy_password_on_rename(original_name.as_deref(), &draft);
        self.config.apply_connection_draft(original_name.as_deref(), &draft);
        self.refresh_menu_config()?;
        self.focus_menu();
        self.components.menu.focus_connections(Some(&draft.name));
      },
    }
    Ok(())
  }

  pub(super) fn delete_named_connection(&mut self, name: &str) -> Result<()> {
    if self.state.connection_name.as_deref() == Some(name) {
      self.overlay_message("Switch away before deleting this connection.");
      return Ok(());
    }
    match persist_db_delete(name) {
      Err(error) => self.overlay_message(error),
      Ok(_) => {
        self.config.remove_named_connection(name);
        self.refresh_menu_config()?;
        self.last_focused_component();
      },
    }
    Ok(())
  }

  pub(super) async fn complete_connection_test(
    &mut self,
    driver: Driver,
    cli: Cli,
    name: String,
    persist: Option<(&str, &Password)>,
  ) -> Result<()> {
    let mut candidate = database_for_driver(driver);
    match candidate.init(cli).await {
      Err(error) => self.overlay_message(error),
      Ok(_) => {
        if let Some((username, password)) = persist {
          self.save_tested_password(&name, username, password);
        }
        self.overlay_message(format!("{CONNECTED_TO_PREFIX}{name}."));
      },
    }
    Ok(())
  }

  pub(super) fn focus_named_connections(&mut self) {
    if self.config.db.is_empty() {
      self.open_new_connection();
      return;
    }
    self.focus_menu();
    self.components.menu.focus_connections(self.state.connection_name.as_deref());
  }

  pub(super) fn report_switch_failure(&mut self, error: color_eyre::eyre::Report) {
    self.set_data_state(Some(Err(error)), None);
    self.set_focus(Focus::Menu);
  }

  fn save_switch_password(&self, name: &str, password: &Password) {
    let Some(conn) = self.config.db.get(name) else {
      return;
    };
    let ConnectionString::Structured { details } = &conn.connection else {
      return;
    };
    if let Err(error) = save_password(name, &details.username, password) {
      log::error!("could not save connection password: {error:#}");
    }
  }

  pub(super) async fn complete_connection_switch(
    &mut self,
    database: &mut Box<dyn Database>,
    tui: &mut tui::Tui,
    action_tx: &mpsc::UnboundedSender<Action>,
    pending: PendingSwitch<'_>,
  ) -> Result<()> {
    let mut candidate = database_for_driver(pending.driver);
    match candidate.init(pending.cli).await {
      Err(error) => {
        self.report_switch_failure(error);
      },
      Ok(_) => {
        if let Some(password) = pending.persist_password {
          self.save_switch_password(&pending.name, password);
        }
        *database = candidate;
        self.apply_successful_switch(pending.driver, pending.name, database.builtin_functions());
        tui.set_title(format!("rainfrog({})", self.state.connection_label))?;
        action_tx.send(Action::LoadMenu)?;
      },
    }
    Ok(())
  }

  pub(super) fn apply_successful_switch(
    &mut self,
    driver: Driver,
    name: String,
    builtins: &[&str],
  ) {
    self.state.driver = driver;
    self.state.connection_name = Some(name.clone());
    self.state.connection_label = name.clone();
    self.completion.cancel_all();
    self.completion.set_builtin_functions(builtins);
    self.components.data.clear_result_tabs();
    self.state.execution_log.clear();
    self.set_focus(Focus::Menu);
    self.components.menu.focus_connections(Some(&name));
  }
}
