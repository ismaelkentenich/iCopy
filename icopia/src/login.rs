//! Sign-in flow (password + 2FA code), shared by `icopia login` and `icopia-login`.
use crate::bridge::Bridge;
use crate::i18n::{t, tf, T};
use crate::source::SourceError;

/// Incorrect codes tolerated before asking to start over.
pub const MAX_CODE_FAILURES: u32 = 3;

/// What the flow needs from the bridge (allows testing with a fake).
pub trait LoginBridge {
    /// `true` if a 2FA code is also needed.
    fn login(&mut self, password: &str) -> Result<bool, SourceError>;
    fn code_2fa(&mut self, code: &str) -> Result<(), SourceError>;
    fn session(&mut self) -> Result<(), SourceError>;
}

impl LoginBridge for Bridge {
    fn login(&mut self, password: &str) -> Result<bool, SourceError> {
        Bridge::login(self, password)
    }
    fn code_2fa(&mut self, code: &str) -> Result<(), SourceError> {
        Bridge::code_2fa(self, code)
    }
    fn session(&mut self) -> Result<(), SourceError> {
        Bridge::session(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// 6-digit code needed.
    AskCode,
    /// Session signed in and verified.
    Done,
    /// Error in current step; can retry.
    Retry(String),
    /// Error requiring starting over (password).
    Failed(String),
}

/// "123 456" -> Some("123456"); anything other than 6 ASCII digits -> None.
pub fn normalize_code(text: &str) -> Option<String> {
    let c: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    (c.len() == 6 && c.chars().all(|c| c.is_ascii_digit())).then_some(c)
}

/// Result of checking saved session before asking for password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionState {
    Valid,
    Expired,
    /// Could not verify (network, bridge...): still offer sign-in.
    Unknown(String),
}

pub fn check_session<P: LoginBridge>(bridge: &mut P) -> SessionState {
    match bridge.session() {
        Ok(()) => SessionState::Valid,
        Err(SourceError::SessionExpired) => SessionState::Expired,
        Err(e) => SessionState::Unknown(e.to_string()),
    }
}

pub struct LoginFlow<P> {
    bridge: P,
    failures: u32,
}

impl<P: LoginBridge> LoginFlow<P> {
    pub fn new(bridge: P) -> Self {
        LoginFlow { bridge, failures: 0 }
    }

    pub fn sign_in(&mut self, password: &str) -> Step {
        match self.bridge.login(password) {
            Ok(true) => Step::AskCode,
            Ok(false) => self.verify_session(),
            Err(SourceError::Credentials(_)) => Step::Retry(t(T::LogIncorrectos).into()),
            Err(e) => Step::Retry(tf(T::LogSinConexion, &[("e", &e)])),
        }
    }

    pub fn verify(&mut self, code: &str) -> Step {
        let Some(code) = normalize_code(code) else {
            return Step::Retry(t(T::LogSeisDigitos).trim_end_matches('.').into());
        };
        match self.bridge.code_2fa(&code) {
            Ok(()) => self.verify_session(),
            Err(SourceError::Credentials(_)) => {
                self.failures += 1;
                if self.failures >= MAX_CODE_FAILURES {
                    Step::Failed(t(T::LogDemasiados).into())
                } else {
                    Step::Retry(t(T::LogCodigoMal).into())
                }
            }
            Err(e) => Step::Failed(tf(T::LogNoVerificado, &[("e", &e)])),
        }
    }

    fn verify_session(&mut self) -> Step {
        match self.bridge.session() {
            Ok(()) => Step::Done,
            Err(e) => Step::Failed(tf(T::LogNoValida, &[("e", &e)])),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[derive(Default)]
    struct Fake {
        login: VecDeque<Result<bool, SourceError>>,
        codes: VecDeque<Result<(), SourceError>>,
        session: VecDeque<Result<(), SourceError>>,
        sent: Vec<String>,
    }

    impl LoginBridge for Fake {
        fn login(&mut self, _password: &str) -> Result<bool, SourceError> {
            self.login.pop_front().expect("unexpected login")
        }
        fn code_2fa(&mut self, code: &str) -> Result<(), SourceError> {
            self.sent.push(code.to_string());
            self.codes.pop_front().expect("unexpected code")
        }
        fn session(&mut self) -> Result<(), SourceError> {
            self.session.pop_front().expect("unexpected session")
        }
    }

    fn bad() -> SourceError {
        SourceError::Credentials("x".into())
    }

    #[test]
    fn normalizes_code() {
        assert_eq!(normalize_code("123456").as_deref(), Some("123456"));
        assert_eq!(normalize_code(" 123 456 ").as_deref(), Some("123456"));
        assert_eq!(normalize_code("12345"), None);
        assert_eq!(normalize_code("1234567"), None);
        assert_eq!(normalize_code("12a456"), None);
        assert_eq!(normalize_code("١٢٣٤٥٦"), None);
        assert_eq!(normalize_code(""), None);
    }

    #[test]
    fn without_2fa_checks_session() {
        let f = Fake { login: [Ok(false)].into(), session: [Ok(())].into(), ..Default::default() };
        assert_eq!(LoginFlow::new(f).sign_in("pw"), Step::Done);
    }

    #[test]
    fn wrong_password() {
        let f = Fake { login: [Err(bad())].into(), ..Default::default() };
        assert!(matches!(LoginFlow::new(f).sign_in("pw"), Step::Retry(_)));
    }

    #[test]
    fn with_2fa_and_good_code() {
        let f = Fake { login: [Ok(true)].into(), codes: [Ok(())].into(), session: [Ok(())].into(), ..Default::default() };
        let mut fl = LoginFlow::new(f);
        assert_eq!(fl.sign_in("pw"), Step::AskCode);
        assert_eq!(fl.verify("123 456"), Step::Done);
        assert_eq!(fl.bridge.sent, vec!["123456"]);
    }

    #[test]
    fn malformed_code_does_not_reach_bridge_or_count() {
        let f = Fake { login: [Ok(true)].into(), codes: [Ok(())].into(), session: [Ok(())].into(), ..Default::default() };
        let mut fl = LoginFlow::new(f);
        fl.sign_in("pw");
        for _ in 0..5 {
            assert!(matches!(fl.verify("12"), Step::Retry(_)));
        }
        assert!(fl.bridge.sent.is_empty());
        assert_eq!(fl.verify("123456"), Step::Done);
    }

    #[test]
    fn retries_code_and_eventually_fails() {
        let f = Fake { login: [Ok(true)].into(), codes: [Err(bad()), Err(bad()), Err(bad())].into(), ..Default::default() };
        let mut fl = LoginFlow::new(f);
        fl.sign_in("pw");
        assert!(matches!(fl.verify("111111"), Step::Retry(_)));
        assert!(matches!(fl.verify("222222"), Step::Retry(_)));
        assert!(matches!(fl.verify("333333"), Step::Failed(_)));
    }

    #[test]
    fn good_code_after_one_failure() {
        let f = Fake {
            login: [Ok(true)].into(),
            codes: [Err(bad()), Ok(())].into(),
            session: [Ok(())].into(),
            ..Default::default()
        };
        let mut fl = LoginFlow::new(f);
        fl.sign_in("pw");
        assert!(matches!(fl.verify("111111"), Step::Retry(_)));
        assert_eq!(fl.verify("222222"), Step::Done);
    }

    #[test]
    fn checks_saved_session() {
        let mut f = Fake { session: [Ok(()), Err(SourceError::SessionExpired), Err(SourceError::Other("no net".into()))].into(), ..Default::default() };
        assert_eq!(check_session(&mut f), SessionState::Valid);
        assert_eq!(check_session(&mut f), SessionState::Expired);
        assert!(matches!(check_session(&mut f), SessionState::Unknown(m) if m.contains("no net")));
    }

    #[test]
    fn invalid_session_at_end_is_failure() {
        let f = Fake { login: [Ok(false)].into(), session: [Err(SourceError::SessionExpired)].into(), ..Default::default() };
        assert!(matches!(LoginFlow::new(f).sign_in("pw"), Step::Failed(_)));
    }

    #[test]
    fn network_error_on_code_is_failure() {
        let f = Fake { login: [Ok(true)].into(), codes: [Err(SourceError::Other("net".into()))].into(), ..Default::default() };
        let mut fl = LoginFlow::new(f);
        fl.sign_in("pw");
        assert!(matches!(fl.verify("123456"), Step::Failed(_)));
    }
}
