//! [`RandomMinter`]: the ids and secrets of a new agent, from the OS's random source.

use std::io;

use nika_kernel::ids::{AgentId, AgentToken, HookToken, SessionId};
use nika_platform::rand::random_bytes;

use crate::features::sessions::domain::start::{MintError, Minter};

/// Draws every id and secret from the OS: nothing of it is derived from a clock, a counter or an
/// earlier value.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct RandomMinter;

impl Minter for RandomMinter {
    fn agent_id(&self) -> Result<AgentId, MintError> {
        draw(random_bytes::<8>).map(AgentId::from_bytes)
    }

    fn session_id(&self) -> Result<SessionId, MintError> {
        draw(random_bytes::<16>).map(SessionId::from_random)
    }

    fn agent_token(&self) -> Result<AgentToken, MintError> {
        draw(random_bytes::<32>).map(AgentToken::from_bytes)
    }

    fn hook_token(&self) -> Result<HookToken, MintError> {
        draw(random_bytes::<32>).map(HookToken::from_bytes)
    }
}

/// `source`'s bytes, or [`MintError`] when it fails: the error of the OS is not kept.
fn draw<const N: usize>(source: fn() -> io::Result<[u8; N]>) -> Result<[u8; N], MintError> {
    source().map_err(|_| MintError)
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::{MintError, Minter, RandomMinter, draw};

    #[test]
    fn pos_every_call_gives_a_new_value_of_the_right_shape() {
        let minter = RandomMinter;
        assert_ne!(minter.agent_id().unwrap(), minter.agent_id().unwrap());
        assert_ne!(minter.session_id().unwrap(), minter.session_id().unwrap());
        let (a, b) = (minter.agent_token().unwrap(), minter.agent_token().unwrap());
        assert_ne!(a.as_str(), b.as_str());
        let (a, b) = (minter.hook_token().unwrap(), minter.hook_token().unwrap());
        assert_ne!(a.as_str(), b.as_str());
        assert_eq!(minter.agent_id().unwrap().as_str().len(), 16);
        assert_eq!(minter.session_id().unwrap().as_str().len(), 36);
        assert_eq!(minter.agent_token().unwrap().as_str().len(), 64);
        assert_eq!(minter.hook_token().unwrap().as_str().len(), 64);
    }

    #[test]
    fn pos_the_two_tokens_of_one_agent_differ() {
        // Fed from one source of bytes by mistake, the two secrets would be one: the hook token
        // sits in a settings value Claude shows, the agent's must not follow from it.
        let minter = RandomMinter;
        let agent = minter.agent_token().unwrap();
        let hook = minter.hook_token().unwrap();
        assert_ne!(agent.as_str(), hook.as_str());
    }

    #[test]
    fn neg_a_source_that_fails_is_a_mint_error_with_no_text_of_the_os() {
        fn broken() -> io::Result<[u8; 4]> {
            Err(io::Error::other("the secret path /somewhere failed"))
        }
        let error = draw(broken).unwrap_err();
        assert_eq!(error, MintError);
        assert_eq!(format!("{error:?}"), "MintError");
    }

    #[test]
    fn pos_a_source_that_works_gives_its_bytes_unchanged() {
        #[allow(
            clippy::unnecessary_wraps,
            reason = "`draw` takes a source that can fail, so the working one has the same signature"
        )]
        fn fixed() -> io::Result<[u8; 3]> {
            Ok([1, 2, 3])
        }
        assert_eq!(draw(fixed), Ok([1, 2, 3]));
    }
}
