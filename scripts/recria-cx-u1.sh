#!/bin/sh
# Recria o container do Elton (cx-u1) na imagem atual, via Manager API (com backup e rollback).
cd /data/state/cortex-broker && ./secret exec devell_cortex_cortex_manager_acesso -- python3 /data/state/cortex-desktop/scripts/manager-atualiza.py atualizar "${1:-cortex-os:integ-7c9d54d}"
