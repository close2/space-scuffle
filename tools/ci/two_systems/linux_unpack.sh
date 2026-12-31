#!/bin/bash
into="/home/Jörg Weiß/Downloads"; mkdir -p "$into"; cp /mnt/d/pk/linux.zip /tmp/ && cd /tmp && unzip -q -o linux.zip -d l && unzip -q -o l/*.zip -d "$into"; rm -rf linux.zip l
chmod +x "$into"/*/space-scuffle; ldd "$into"/*/space-scuffle | grep 'not found'; "$into"/*/space-scuffle --content-identity
