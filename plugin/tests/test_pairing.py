"""Testes do pareamento: código de uso único, expiração, limites de tentativa, token com hash, um app por usuário."""
import json
import os
import stat

import pytest

DEVICE = {"name": "Mac do Fernando", "os": "macos", "app_version": "0.1.0", "locale": "pt-BR"}


class Clock:
    def __init__(self):
        self.t = 1_000_000.0

    def __call__(self):
        return self.t

    def advance(self, s):
        self.t += s


@pytest.fixture
def clock():
    return Clock()


@pytest.fixture
def store(pairing_mod, clock, tmp_path):
    return pairing_mod.PairingStore(tmp_path / "pairing.json", clock=clock)


def _wrong(store, origin="1.1.1.1", n=1):
    for _ in range(n):
        with pytest.raises(Exception):
            store.redeem("ZZZZ-ZZZZ", origin, DEVICE)


def test_code_has_expected_format_and_alphabet(store, P):
    for _ in range(50):
        code = store.issue_code()["code"]
        assert P.CODE_RE.match(code)
        assert not set(code) & set("IO01")        # sem I, O (e o alfabeto não tem 0 nem 1)


def test_redeem_returns_token_once_and_pairs(store, P):
    code = store.issue_code()["code"]
    res = store.redeem(code, "1.1.1.1", DEVICE)
    assert P.TOKEN_RE.match(res["token"]) and res["replaced_device_id"] is None
    assert store.is_paired() and store.device()["name"] == "Mac do Fernando"
    assert "token_hash" not in store.device() and "token" not in store.device()


def test_code_is_single_use(store, pairing_mod):
    code = store.issue_code()["code"]
    store.redeem(code, "1.1.1.1", DEVICE)
    with pytest.raises(pairing_mod.PairingError) as e:
        store.redeem(code, "1.1.1.1", DEVICE)
    assert e.value.code == "pairing_invalid"


def test_code_is_case_insensitive_and_trimmed(store):
    code = store.issue_code()["code"]
    assert store.redeem("  " + code.lower() + " ", "1.1.1.1", DEVICE)["token"]


def test_code_expires_after_ten_minutes(store, pairing_mod, clock):
    code = store.issue_code()["code"]
    clock.advance(599)
    assert store.has_pending_code()
    clock.advance(2)
    assert not store.has_pending_code()
    with pytest.raises(pairing_mod.PairingError) as e:
        store.redeem(code, "1.1.1.1", DEVICE)
    assert e.value.code == "pairing_expired"


def test_issuing_a_new_code_invalidates_the_previous_one(store, pairing_mod):
    first = store.issue_code()["code"]
    second = store.issue_code()["code"]
    with pytest.raises(pairing_mod.PairingError):
        store.redeem(first, "1.1.1.1", DEVICE)
    assert store.redeem(second, "2.2.2.2", DEVICE)["token"]


def test_five_wrong_codes_invalidate_all_pending_codes(store, pairing_mod):
    code = store.issue_code()["code"]
    for i in range(5):                                   # origens diferentes: só o limite global dispara
        with pytest.raises(pairing_mod.PairingError):
            store.redeem("ZZZZ-ZZZZ", f"9.9.9.{i}", DEVICE)
    assert not store.has_pending_code()
    with pytest.raises(pairing_mod.PairingError) as e:   # nem o código certo vale mais
        store.redeem(code, "8.8.8.8", DEVICE)
    assert e.value.code == "pairing_invalid"


def test_four_wrong_codes_do_not_burn_the_code(store):
    code = store.issue_code()["code"]
    for i in range(4):
        _wrong(store, origin=f"9.9.9.{i}")
    assert store.redeem(code, "8.8.8.8", DEVICE)["token"]


def test_origin_is_blocked_for_fifteen_minutes_after_five_failures(store, pairing_mod, clock):
    store.issue_code()
    _wrong(store, origin="6.6.6.6", n=5)
    code = store.issue_code()["code"]                    # código novo e válido
    with pytest.raises(pairing_mod.PairingError) as e:
        store.redeem(code, "6.6.6.6", DEVICE)
    assert e.value.code == "rate_limited" and 1 <= e.value.retry_after_s <= 900
    assert store.redeem(code, "7.7.7.7", DEVICE)["token"]  # outra origem não é afetada
    clock.advance(901)
    code2 = store.issue_code()["code"]
    assert store.redeem(code2, "6.6.6.6", DEVICE)["token"]  # bloqueio expirou


def test_failures_outside_the_window_do_not_accumulate(store, pairing_mod, clock):
    for _ in range(4):
        store.issue_code()
        _wrong(store, origin="5.5.5.5", n=1)
        clock.advance(400)                               # 4 falhas espalhadas em mais de 15 min
    store.issue_code()
    _wrong(store, origin="5.5.5.5", n=1)
    code = store.issue_code()["code"]
    assert store.redeem(code, "5.5.5.5", DEVICE)["token"]


def test_malformed_code_counts_as_failure(store, pairing_mod):
    store.issue_code()
    for junk in ["", "abc", "ABCD2345", "IIII-OOOO", None]:
        with pytest.raises(pairing_mod.PairingError) as e:
            store.redeem(junk, "4.4.4.4", DEVICE)
        assert e.value.code in ("pairing_invalid", "rate_limited")


def test_token_authenticates_and_unknown_token_does_not(store, pairing_mod):
    token = store.redeem(store.issue_code()["code"], "1.1.1.1", DEVICE)["token"]
    assert store.authenticate_token(token, "1.1.1.1")["device"]["name"] == "Mac do Fernando"
    with pytest.raises(pairing_mod.PairingError) as e:
        store.authenticate_token("A" * 43, "1.1.1.1")
    assert e.value.code == "token_invalid"
    with pytest.raises(pairing_mod.PairingError) as e:
        store.authenticate_token("curto", "1.1.1.1")
    assert e.value.code == "token_invalid"


def test_token_guessing_is_rate_limited(store, pairing_mod):
    for _ in range(5):
        with pytest.raises(pairing_mod.PairingError):
            store.authenticate_token("B" * 43, "3.3.3.3")
    with pytest.raises(pairing_mod.PairingError) as e:
        store.authenticate_token("B" * 43, "3.3.3.3")
    assert e.value.code == "rate_limited"


def test_only_one_device_per_user_new_pairing_revokes_the_old_one(store, pairing_mod):
    first = store.redeem(store.issue_code()["code"], "1.1.1.1", DEVICE)
    second = store.redeem(store.issue_code()["code"], "1.1.1.1", {**DEVICE, "name": "PC novo", "os": "windows"})
    assert second["replaced_device_id"] == first["device"]["device_id"]
    assert store.device()["name"] == "PC novo"
    with pytest.raises(pairing_mod.PairingError) as e:
        store.authenticate_token(first["token"], "1.1.1.1")
    assert e.value.code == "token_revoked"
    assert store.authenticate_token(second["token"], "1.1.1.1")


def test_revoke_blocks_the_token(store, pairing_mod):
    res = store.redeem(store.issue_code()["code"], "1.1.1.1", DEVICE)
    assert store.revoke() == res["device"]["device_id"]
    assert not store.is_paired() and store.revoke() is None
    with pytest.raises(pairing_mod.PairingError) as e:
        store.authenticate_token(res["token"], "1.1.1.1")
    assert e.value.code == "token_revoked"


def test_storage_has_hashes_only_and_is_private(store, tmp_path):
    code = store.issue_code()["code"]
    token = store.redeem(code, "1.1.1.1", DEVICE)["token"]
    path = tmp_path / "pairing.json"
    raw = path.read_text(encoding="utf-8")
    assert token not in raw and code not in raw and code.replace("-", "") not in raw
    data = json.loads(raw)
    assert len(data["device"]["token_hash"]) == 64          # SHA-256 em hexadecimal
    if os.name == "posix":
        assert stat.S_IMODE(path.stat().st_mode) == 0o600


def test_state_survives_restart_but_pending_codes_do_not(pairing_mod, clock, tmp_path):
    s1 = pairing_mod.PairingStore(tmp_path / "p.json", clock=clock)
    token = s1.redeem(s1.issue_code()["code"], "1.1.1.1", DEVICE)["token"]
    s1.issue_code()
    s2 = pairing_mod.PairingStore(tmp_path / "p.json", clock=clock)
    assert s2.is_paired() and s2.authenticate_token(token, "1.1.1.1")
    assert not s2.has_pending_code()                         # código pendente só vive na memória
    s2.revoke()
    s3 = pairing_mod.PairingStore(tmp_path / "p.json", clock=clock)
    with pytest.raises(pairing_mod.PairingError) as e:
        s3.authenticate_token(token, "1.1.1.1")
    assert e.value.code == "token_revoked"


def test_corrupt_storage_file_starts_clean(pairing_mod, clock, tmp_path):
    (tmp_path / "p.json").write_text("{isto nao e json", encoding="utf-8")
    s = pairing_mod.PairingStore(tmp_path / "p.json", clock=clock)
    assert not s.is_paired() and s.issue_code()["code"]
