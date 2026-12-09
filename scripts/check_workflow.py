"""Confere a sintaxe e os invariantes do workflow de build do Cortex Desktop.

Sem YAML na biblioteca padrao do Python, este script traz um leitor YAML
minimo (bloco, sequencia, escalar, citacao, comentario, documento unico) do
tamanho suficiente para o arquivo que geramos. Nao tenta cobrir YAML inteiro:
se aparecer um recurso fora do subconjunto suportado, ERRO em vez de passar.

Invariantes verificadas:
  1. o YAML abre e fecha sem erro de indentacao, chave duplicada ou tag;
  2. toda `uses:` fixa a versao (tag exata ou @sha), nunca `@main`/`@master`;
  3. `permissions:` existe e nao inclui `write-all` nem `contents: write`;
  4. os jobs `test` e `build` existem e `build` depende de `test`;
  5. a matriz tem macOS e Windows com dmg e msi;
  6. `cargo test` roda antes do empacotamento;
  7. todo `secrets.X` citado esta documentado em docs/build.md;
  8. nenhum passo usa `git push`, `gh release` ou `--publish`;
  9. nenhum caractere vietnamita e nenhum travessao longo nos dois arquivos;
 10. todo campo `if:` que compara `steps.<id>.outputs` aponta para um id real.

Uso: python3 check_workflow.py .github/workflows/build.yml docs/build.md
Sai 0 se tudo passa, 1 com a lista de erros, 2 com uso errado.
"""

from __future__ import annotations

import re
import sys

# Letras com diacriticos do vietnamita (nao existem em portugues).
VIETNAMITA = set("ăâđêôơưĂÂĐÊÔƠƯạảấầẩẫậắằẳẵặẹẻẽếềểễệỉịọỏốồổỗộớờởỡợụủứừửữựỳỵỷỹ")
TRAVESSAO_LONGO = "\u2014"


# ---------------------------------------------------------------------------
# Leitor YAML minimo
# ---------------------------------------------------------------------------


class YamlError(Exception):
    """Erro de sintaxe no subconjunto YAML suportado."""


def _sem_comentario(linha: str) -> str:
    """Tira o comentario `#` que nao esteja dentro de aspas."""
    saida = []
    aspas = None
    for i, ch in enumerate(linha):
        if aspas:
            saida.append(ch)
            if ch == aspas:
                aspas = None
            continue
        if ch in "'\"":
            aspas = ch
            saida.append(ch)
            continue
        if ch == "#" and (i == 0 or linha[i - 1] in " \t"):
            break
        saida.append(ch)
    return "".join(saida).rstrip()


def _escalar(texto: str):
    texto = texto.strip()
    if texto == "":
        return None
    if texto == "[]":
        return []
    if texto == "{}":
        return {}
    if texto in ("true", "True"):
        return True
    if texto in ("false", "False"):
        return False
    if texto in ("null", "~"):
        return None
    if len(texto) >= 2 and texto[0] == texto[-1] and texto[0] in "'\"":
        return texto[1:-1]
    if texto.startswith(("&", "*", "!!")):
        raise YamlError(f"recurso YAML nao suportado: {texto[:20]}")
    if texto.startswith(("|", ">")):
        raise YamlError("bloco escalar (| ou >) nao suportado neste leitor")
    return texto


def parse_yaml(texto: str):
    linhas = []
    for numero, bruta in enumerate(texto.splitlines(), start=1):
        util = _sem_comentario(bruta)
        if not util.strip():
            continue
        if util.strip() in ("---", "..."):
            if linhas:
                raise YamlError(f"linha {numero}: documento multiplo nao suportado")
            continue
        recuo = len(util) - len(util.lstrip(" "))
        if "\t" in util[: len(util) - len(util.lstrip(" \t"))]:
            raise YamlError(f"linha {numero}: tabulacao na indentacao")
        linhas.append([recuo, util.strip(), numero])
    if not linhas:
        return {}
    valor, pos = _bloco(linhas, 0, linhas[0][0])
    if pos != len(linhas):
        raise YamlError(f"linha {linhas[pos][2]}: conteudo sobrando")
    return valor


def _bloco(linhas, pos, recuo):
    if pos >= len(linhas):
        return None, pos
    if linhas[pos][1].startswith("- "):
        return _lista(linhas, pos, recuo)
    return _mapa(linhas, pos, recuo)


def _lista(linhas, pos, recuo):
    itens = []
    while pos < len(linhas):
        atual, texto, numero = linhas[pos]
        if atual < recuo:
            break
        if atual > recuo:
            raise YamlError(f"linha {numero}: recuo inesperado")
        if not texto.startswith("- "):
            break
        resto = texto[2:]
        if re.match(r"^[A-Za-z_][\w\-.]*:(\s|$)", resto):
            # Item que abre um mapa na propria linha do traco.
            sub = [[recuo + 2, resto, numero]]
            pos += 1
            while pos < len(linhas) and linhas[pos][0] > recuo:
                sub.append(linhas[pos])
                pos += 1
            itens.append(_mapa(sub, 0, sub[0][0]))
            continue
        itens.append(_escalar(resto))
        pos += 1
    return itens, pos


def _mapa(linhas, pos, recuo):
    mapa = {}
    while pos < len(linhas):
        atual, texto, numero = linhas[pos]
        if atual < recuo:
            break
        if atual > recuo:
            raise YamlError(f"linha {numero}: recuo inesperado")
        if texto.startswith("- "):
            break
        if ":" not in texto:
            raise YamlError(f"linha {numero}: esperava 'chave: valor'")
        chave, resto = texto.split(":", 1)
        chave = chave.strip()
        if not chave:
            raise YamlError(f"linha {numero}: chave vazia")
        if chave in mapa:
            raise YamlError(f"linha {numero}: chave duplicada '{chave}'")
        pos += 1
        if resto.strip() == "":
            if pos < len(linhas) and linhas[pos][0] > recuo:
                valor, pos = _bloco(linhas, pos, linhas[pos][0])
            elif pos < len(linhas) and linhas[pos][0] == recuo and linhas[pos][1].startswith("- "):
                valor, pos = _lista(linhas, pos, recuo)
            else:
                valor = None
        else:
            valor = _escalar(resto)
        mapa[chave] = valor
    return mapa, pos


# ---------------------------------------------------------------------------
# Invariantes
# ---------------------------------------------------------------------------


def _passos(job) -> list[dict]:
    return [p for p in (job.get("steps") or []) if isinstance(p, dict)]


def _texto_limpo(caminho: str) -> list[str]:
    return open(caminho, encoding="utf-8").read().splitlines()


def verificar_workflow(caminho_yml: str, caminho_doc: str) -> list[str]:
    erros: list[str] = []
    linhas = _texto_limpo(caminho_yml)
    bruto = "\n".join(linhas)

    try:
        doc = parse_yaml(bruto)
    except YamlError as exc:
        return [f"YAML invalido: {exc}"]
    if not isinstance(doc, dict):
        return ["documento raiz nao e um mapa"]

    gatilhos = doc.get("on")
    if not isinstance(gatilhos, dict):
        erros.append("falta o bloco 'on' com os gatilhos")
    else:
        tags = (gatilhos.get("push") or {}).get("tags") or []
        if not any("v[0-9]" in str(t) for t in tags):
            erros.append("gatilho de tag de versao ausente em on.push.tags")
        if "workflow_dispatch" not in gatilhos:
            erros.append("falta on.workflow_dispatch (disparo manual)")

    perm = doc.get("permissions")
    if perm is None:
        erros.append("falta 'permissions:' no topo")
    elif perm == "write-all":
        erros.append("permissions: write-all nao e minimo")
    elif isinstance(perm, dict) and perm.get("contents") == "write":
        erros.append("permissions.contents: write nao e necessario (nao ha release)")

    jobs = doc.get("jobs") or {}
    if not isinstance(jobs, dict):
        return erros + ["'jobs' nao e um mapa"]
    for obrigatorio in ("test", "build"):
        if obrigatorio not in jobs:
            erros.append(f"job '{obrigatorio}' ausente")
    if "build" in jobs and (jobs["build"] or {}).get("needs") != "test":
        erros.append("job 'build' precisa de needs: test")

    matriz = (((jobs.get("build") or {}).get("strategy") or {}).get("matrix") or {})
    incluir = [i for i in (matriz.get("include") or []) if isinstance(i, dict)]
    alvos = " ".join(f"{i.get('os', '')} {i.get('bundles', '')}".lower() for i in incluir)
    for token in ("macos", "windows", "dmg", "msi"):
        if token not in alvos:
            erros.append(f"matriz do build sem '{token}'")

    ids_por_job: dict[str, set[str]] = {}
    for nome_job, job in jobs.items():
        if not isinstance(job, dict):
            continue
        ids = ids_por_job.setdefault(nome_job, set())
        indice_teste, indice_build = None, None
        for i, passo in enumerate(_passos(job)):
            if passo.get("id"):
                ids.add(str(passo["id"]))
            run = " ".join(str(passo.get("run", "")).split())
            uses = passo.get("uses")
            if "cargo test" in run and indice_teste is None:
                indice_teste = i
            if uses and "tauri-action" in str(uses) and indice_build is None:
                indice_build = i
            if uses is None:
                continue
            ref = str(uses).split("@", 1)
            if len(ref) != 2 or not ref[1]:
                erros.append(f"uses sem versao: {uses}")
                continue
            versao = ref[1]
            if versao in ("main", "master", "HEAD"):
                erros.append(f"uses aponta para branch movel: {uses}")
            elif not re.fullmatch(r"v?\d+(\.\d+){0,2}(-[0-9A-Za-z.]+)?|[0-9a-f]{40}", versao):
                erros.append(f"uses com versao nao reconhecida: {uses}")
        if indice_build is not None and indice_teste is not None and indice_teste > indice_build:
            erros.append(f"job {nome_job}: cargo test depois do empacotamento")
        if indice_build is not None and indice_teste is None and nome_job == "build":
            erros.append("job build nao roda cargo test e nao depende de job com teste")

    for nome_job, job in jobs.items():
        if not isinstance(job, dict):
            continue
        for passo in _passos(job):
            for alvo in re.findall(r"steps\.([A-Za-z0-9_\-]+)\.", str(passo.get("if", ""))):
                if alvo not in ids_por_job.get(nome_job, set()):
                    erros.append(f"job {nome_job}: if cita steps.{alvo}, que nao existe")

    doc_md = open(caminho_doc, encoding="utf-8").read()
    for segredo in sorted(set(re.findall(r"secrets\.([A-Z0-9_]+)", bruto))):
        if segredo == "GITHUB_TOKEN":
            continue
        if segredo not in doc_md:
            erros.append(f"secret {segredo} nao documentado em docs/build.md")

    for proibido in ("git push", "gh release", "--publish", "create-release"):
        if proibido in bruto:
            erros.append(f"passo proibido no workflow: {proibido}")

    return erros


def verificar_texto(caminho: str, rotulo: str) -> list[str]:
    erros = []
    for numero, linha in enumerate(_texto_limpo(caminho), start=1):
        for ch in linha:
            if ch in VIETNAMITA:
                erros.append(f"{rotulo} linha {numero}: caractere vietnamita {ch!r}")
                break
            if ch == TRAVESSAO_LONGO:
                erros.append(f"{rotulo} linha {numero}: travessao longo")
                break
    return erros


def main(argv: list[str]) -> int:
    if len(argv) != 3:
        print("uso: python3 check_workflow.py <workflow.yml> <docs/build.md>", file=sys.stderr)
        return 2
    caminho_yml, caminho_doc = argv[1], argv[2]
    erros = verificar_workflow(caminho_yml, caminho_doc)
    erros += verificar_texto(caminho_yml, caminho_yml)
    erros += verificar_texto(caminho_doc, caminho_doc)
    if erros:
        print(f"FALHOU: {len(erros)} problema(s)")
        for erro in erros:
            print(f"  - {erro}")
        return 1
    print("OK: sintaxe YAML valida e invariantes do workflow conferidas")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
