use crate::{chat::ChatRuntime, skills::SkillRuntime};
use std::ops::Deref;
use tauri::{
    ipc::{CommandArg, CommandItem, InvokeError},
    Manager, Runtime, State,
};
use tokio::sync::{RwLock, RwLockReadGuard};

/// The account client installs both resources together after verifying the workspace.
/// A command holds a read lease until it finishes. Logout drains those leases
/// before releasing either resource or admitting the next account.
pub(crate) type PersonalRuntimes = RwLock<Option<WorkspaceRuntimes>>;

pub(crate) struct WorkspaceRuntimes {
    pub(crate) chat: ChatRuntime,
    pub(crate) skills: SkillRuntime,
}

pub(crate) trait WorkspaceResource: Send + Sync + 'static {
    fn in_workspace(workspace: &WorkspaceRuntimes) -> &Self;
}

impl WorkspaceResource for ChatRuntime {
    fn in_workspace(workspace: &WorkspaceRuntimes) -> &Self {
        &workspace.chat
    }
}

impl WorkspaceResource for SkillRuntime {
    fn in_workspace(workspace: &WorkspaceRuntimes) -> &Self {
        &workspace.skills
    }
}

pub enum WorkspaceState<'a, T: Send + Sync + 'static> {
    Fixed(State<'a, T>),
    Personal(RwLockReadGuard<'a, T>),
}

impl<T: Send + Sync + 'static> Deref for WorkspaceState<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        match self {
            Self::Fixed(state) => state,
            Self::Personal(resource) => resource,
        }
    }
}

impl<'a, T: Send + Sync + 'static> WorkspaceState<'a, T> {
    fn personal(slot: &'a PersonalRuntimes) -> Option<Self>
    where
        T: WorkspaceResource,
    {
        let guard = slot.try_read().ok()?;
        RwLockReadGuard::try_map(guard, |slot| slot.as_ref().map(T::in_workspace))
            .ok()
            .map(Self::Personal)
    }

    pub(crate) fn get<R: Runtime>(manager: &'a impl Manager<R>) -> Option<Self>
    where
        T: WorkspaceResource,
    {
        if let Some(slot) = manager.try_state::<PersonalRuntimes>() {
            Self::personal(slot.inner())
        } else {
            manager.try_state::<T>().map(Self::Fixed)
        }
    }
}

impl<'a, R: Runtime, T: WorkspaceResource> CommandArg<'a, R> for WorkspaceState<'a, T> {
    fn from_command(command: CommandItem<'a, R>) -> Result<Self, InvokeError> {
        use crate::native_auth::{personal, CommandError, NativeAuthError};
        let Some(slot) = command.message.state_ref().try_get::<PersonalRuntimes>() else {
            return State::from_command(command).map(Self::Fixed);
        };
        if personal::verified() {
            if let Some(resource) = Self::personal(slot.inner()) {
                return Ok(resource);
            }
        }
        Err(CommandError::from(NativeAuthError::SignedOut).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_auth::{personal::Workspace, NativeAuthRuntime};
    use uuid::Uuid;

    #[tokio::test]
    async fn logout_drains_both_workspace_resources_before_the_next_account() {
        let directory = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(Uuid::now_v7().to_string());
        let auth =
            NativeAuthRuntime::from_environment_with_test_profile(None, false, Default::default());
        let resources = |ws| WorkspaceRuntimes {
            chat: ChatRuntime::from_personal(&directory, ws, auth.clone(), None).unwrap(),
            skills: SkillRuntime::disabled(),
        };
        let first = Workspace {
            user_id: Uuid::now_v7(),
            tenant_id: Uuid::now_v7(),
        };
        let second = Workspace {
            user_id: Uuid::now_v7(),
            tenant_id: Uuid::now_v7(),
        };
        let slot = PersonalRuntimes::new(Some(resources(first)));
        let chat = WorkspaceState::<ChatRuntime>::personal(&slot).unwrap();
        let skills = WorkspaceState::<SkillRuntime>::personal(&slot).unwrap();
        assert!(chat.matches_personal(first));
        assert!(slot.try_write().is_err());
        drop(chat);
        assert!(slot.try_write().is_err());
        drop(skills);
        slot.write().await.take();
        assert!(WorkspaceState::<ChatRuntime>::personal(&slot).is_none());
        assert!(WorkspaceState::<SkillRuntime>::personal(&slot).is_none());
        *slot.write().await = Some(resources(second));
        let next = WorkspaceState::<ChatRuntime>::personal(&slot).unwrap();
        assert!(next.matches_personal(second));
        assert!(!next.matches_personal(first));
        drop(next);
        drop(slot);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
