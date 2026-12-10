"""Pareamento por código de uso único e token de sessão, com limites de tentativa.

Regras (PROTOCOL.md seção 3):
  - o código nasce no dashboard do dono (issue_code), formato XXXX-XXXX, uso único, vale 10 min;
  - 5 códigos errados (em qualquer origem) invalidam TODOS os códigos pendentes;
  - por origem, 5 falhas em 15 min bloqueiam novas tentativas por 15 min;
  - o token tem 256 bits, vai ao app uma única vez, e o servidor guarda só o SHA-256;
  - UM dispositivo pareado por TIPO e por usuário: um app "desktop" e uma extensão "browser" convivem; parear de
    novo o mesmo tipo substitui (e revoga) o anterior daquele tipo, sem tocar no outro.
Códigos pendentes ficam só na memória: reiniciar o servidor os invalida, o que é o lado seguro.
"""
from __future__ import annotations

import hashlib
import hmac
import json
import os
import secrets
import tempfile
import threading
import time
from pathlib import Path
from typing import Callable, Dict, List, Optional

from . import protocol as P

CODE_TTL_S = 600
MAX_CODE_FAILURES = 5
ORIGIN_MAX_FAILURES = 5
ORIGIN_WINDOW_S = 900
ORIGIN_BLOCK_S = 900
_EXPIRED_KEEP_S = 3600     # guarda o hash de código vencido para dizer "expirou" em vez de "inválido"
_ORIGINS_MAX = 2000
_REVOKED_MAX = 20


class PairingError(Exception):
    def __init__(self, code: str, message: str, retry_after_s: Optional[int] = None):
        super().__init__(message)
        self.code = code
        self.message = message
        self.retry_after_s = retry_after_s


def normalize_code(code: str) -> str:
    return str(code or "").strip().upper()


def _token_hash(token: str) -> str:
    return hashlib.sha256(token.encode("utf-8")).hexdigest()


class PairingStore:
    def __init__(self, path: Optional[Path] = None, clock: Callable[[], float] = time.time):
        self._path = Path(path) if path else None
        self._clock = clock
        self._lock = threading.RLock()
        self._secret: bytes = b""
        self._devices: Dict[str, dict] = {}          # tipo ("desktop" | "browser") -> dispositivo pareado
        self._revoked: List[str] = []
        self._codes: Dict[str, float] = {}          # hash do código -> vencimento
        self._expired: Dict[str, float] = {}        # hash -> quando venceu
        self._code_failures = 0
        self._origin_fails: Dict[str, List[float]] = {}
        self._origin_blocked: Dict[str, float] = {}
        self._load()

    # ---------- persistência ----------
    def _load(self) -> None:
        data = {}
        if self._path and self._path.is_file():
            try:
                data = json.loads(self._path.read_text(encoding="utf-8"))
            except (OSError, ValueError):
                data = {}
        sec = data.get("secret")
        try:
            self._secret = bytes.fromhex(sec) if isinstance(sec, str) and len(sec) == 64 else b""
        except ValueError:
            self._secret = b""
        devs = data.get("devices")
        if not isinstance(devs, dict):
            devs = {}
        legacy = data.get("device")       # formato antigo: um só dispositivo, sempre o app desktop
        if isinstance(legacy, dict) and "desktop" not in devs:
            devs = {**devs, "desktop": legacy}
        for kind, dev in devs.items():
            if (kind in P.DEVICE_KINDS and isinstance(dev, dict) and isinstance(dev.get("token_hash"), str)
                    and isinstance(dev.get("device_id"), str)):
                self._devices[kind] = {**dev, "kind": kind}
        rev = data.get("revoked")
        if isinstance(rev, list):
            self._revoked = [r for r in rev if isinstance(r, str)][-_REVOKED_MAX:]
        if not self._secret:
            self._secret = secrets.token_bytes(32)
            self._save()

    def _save(self) -> None:
        if not self._path:
            return
        # "device" continua gravado (o app desktop) para uma versão anterior do plugin ainda ler o arquivo.
        body = json.dumps({"secret": self._secret.hex(), "device": self._devices.get("desktop"),
                           "devices": self._devices, "revoked": self._revoked})
        self._path.parent.mkdir(parents=True, exist_ok=True)
        fd, tmp = tempfile.mkstemp(dir=str(self._path.parent), prefix=".pairing-")
        try:
            with os.fdopen(fd, "w", encoding="utf-8") as f:
                os.chmod(tmp, 0o600)      # só o dono do processo lê: o arquivo guarda hashes e o segredo do HMAC
                f.write(body)
            os.replace(tmp, self._path)
        except OSError:
            try:
                os.unlink(tmp)
            except OSError:
                pass
            raise

    # ---------- utilidades ----------
    def _code_hash(self, code: str) -> str:
        return hmac.new(self._secret, code.encode("utf-8"), hashlib.sha256).hexdigest()

    def _purge(self) -> None:
        now = self._clock()
        for h, exp in list(self._codes.items()):
            if exp <= now:
                self._expired[h] = exp
                del self._codes[h]
        for h, exp in list(self._expired.items()):
            if exp + _EXPIRED_KEEP_S <= now:
                del self._expired[h]
        for o, until in list(self._origin_blocked.items()):
            if until <= now:
                del self._origin_blocked[o]
        for o, stamps in list(self._origin_fails.items()):
            fresh = [t for t in stamps if t > now - ORIGIN_WINDOW_S]
            if fresh:
                self._origin_fails[o] = fresh
            else:
                del self._origin_fails[o]

    def _check_origin(self, origin: str) -> None:
        until = self._origin_blocked.get(origin)
        if until and until > self._clock():
            raise PairingError("rate_limited", "muitas tentativas; aguarde para tentar de novo",
                               retry_after_s=max(1, int(until - self._clock())))

    def _fail_origin(self, origin: str) -> None:
        now = self._clock()
        stamps = self._origin_fails.setdefault(origin, [])
        stamps.append(now)
        if len(stamps) >= ORIGIN_MAX_FAILURES:
            self._origin_blocked[origin] = now + ORIGIN_BLOCK_S
            self._origin_fails.pop(origin, None)
        if len(self._origin_fails) > _ORIGINS_MAX:       # teto de memória contra varredura de IPs
            self._origin_fails.pop(next(iter(self._origin_fails)), None)

    # ---------- código ----------
    def issue_code(self) -> dict:
        """Gera um código novo. Invalida qualquer código pendente anterior."""
        with self._lock:
            self._purge()
            self._codes.clear()
            raw = "".join(secrets.choice(P.CODE_ALPHABET) for _ in range(8))
            code = f"{raw[:4]}-{raw[4:]}"
            self._codes[self._code_hash(code)] = self._clock() + CODE_TTL_S
            self._code_failures = 0
            return {"code": code, "expires_in_s": CODE_TTL_S}

    def has_pending_code(self) -> bool:
        with self._lock:
            self._purge()
            return bool(self._codes)

    def redeem(self, code: str, origin: str, device_info: dict, kind: str = P.DEFAULT_KIND) -> dict:
        """Troca um código válido por um token. Levanta PairingError. Só substitui o dispositivo do MESMO tipo."""
        if kind not in P.DEVICE_KINDS:
            raise PairingError("pairing_invalid", "tipo de dispositivo inválido")
        with self._lock:
            self._purge()
            self._check_origin(origin)
            norm = normalize_code(code)
            digest = self._code_hash(norm)
            matched = None
            for stored in self._codes:                  # sem sair no primeiro acerto: tempo não depende da posição
                if hmac.compare_digest(stored, digest):
                    matched = stored
            if matched is None or not P.CODE_RE.match(norm):
                was_expired = any(hmac.compare_digest(s, digest) for s in self._expired)
                self._fail_origin(origin)
                self._code_failures += 1
                if self._code_failures >= MAX_CODE_FAILURES:
                    self._codes.clear()
                if was_expired:
                    raise PairingError("pairing_expired", "o código expirou; gere outro no painel")
                raise PairingError("pairing_invalid", "código inválido")
            # sucesso: uso único, e nenhum outro código fica valendo
            self._codes.clear()
            self._code_failures = 0
            self._origin_fails.pop(origin, None)
            token = secrets.token_urlsafe(32)           # 43 caracteres, 256 bits
            now = self._clock()
            old = self._devices.get(kind)
            if old:
                self._revoked = (self._revoked + [old["token_hash"]])[-_REVOKED_MAX:]
            self._devices[kind] = {
                "kind": kind, "device_id": secrets.token_urlsafe(12), "token_hash": _token_hash(token),
                "name": device_info.get("name", ""), "os": device_info.get("os", ""),
                "app_version": device_info.get("app_version", ""), "locale": device_info.get("locale", ""),
                "paired_at": now, "last_seen": now,
            }
            self._save()
            return {"token": token, "device": self._public(self._devices[kind]),
                    "replaced_device_id": old["device_id"] if old else None}

    # ---------- token ----------
    def authenticate_token(self, token: str, origin: str, kind: Optional[str] = None) -> dict:
        """Confere um token na reconexão. Levanta PairingError (token_invalid, token_revoked, rate_limited).
        Com `kind`, o token só vale para o tipo de dispositivo em que foi emitido."""
        with self._lock:
            self._purge()
            self._check_origin(origin)
            if not isinstance(token, str) or not P.TOKEN_RE.match(token):
                self._fail_origin(origin)
                raise PairingError("token_invalid", "token inválido")
            digest = _token_hash(token)
            for dev_kind, dev in self._devices.items():
                if hmac.compare_digest(dev["token_hash"], digest):
                    if kind is not None and kind != dev_kind:
                        self._fail_origin(origin)
                        raise PairingError("token_invalid", "este token é de outro tipo de dispositivo")
                    dev["last_seen"] = self._clock()
                    return {"device": self._public(dev), "replaced_device_id": None}
            if any(hmac.compare_digest(r, digest) for r in self._revoked):
                raise PairingError("token_revoked", "este dispositivo foi revogado; pareie de novo")
            self._fail_origin(origin)
            raise PairingError("token_invalid", "token desconhecido; pareie de novo")

    def revoke(self, kind: str = P.DEFAULT_KIND) -> Optional[str]:
        """Revoga o dispositivo pareado do tipo dado (padrão: o app desktop). Retorna o device_id revogado,
        ou None se não havia."""
        with self._lock:
            dev = self._devices.pop(kind, None)
            if not dev:
                return None
            self._revoked = (self._revoked + [dev["token_hash"]])[-_REVOKED_MAX:]
            self._save()
            return dev["device_id"]

    def touch(self, kind: str = P.DEFAULT_KIND) -> None:
        with self._lock:
            dev = self._devices.get(kind)
            if dev:
                dev["last_seen"] = self._clock()

    # ---------- consulta ----------
    @staticmethod
    def _public(dev: dict) -> dict:
        """O que pode sair do servidor sobre o dispositivo: nunca o hash do token."""
        out = {k: dev.get(k) for k in ("device_id", "name", "os", "app_version", "locale", "paired_at", "last_seen")}
        out["kind"] = dev.get("kind") or P.DEFAULT_KIND
        return out

    def device(self, kind: str = P.DEFAULT_KIND) -> Optional[dict]:
        with self._lock:
            dev = self._devices.get(kind)
            return self._public(dev) if dev else None

    def devices(self) -> Dict[str, dict]:
        with self._lock:
            return {k: self._public(d) for k, d in self._devices.items()}

    def is_paired(self, kind: str = P.DEFAULT_KIND) -> bool:
        with self._lock:
            return kind in self._devices

    def is_paired_any(self) -> bool:
        with self._lock:
            return bool(self._devices)
