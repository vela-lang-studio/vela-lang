use super::Session;

pub(super) fn check(session: &Session) {
    session.expect(
        include_str!("../../examples/verified/owned_bytes.vela"),
        b"",
        b"42\n",
    );
}
