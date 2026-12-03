# XISO Xbox

Extrator, explorador, criador e conversor de imagens **Xbox XISO / XDVDFS** com interface gráfica nativa escrita em **Rust puro** usando [`eframe`/`egui`](https://github.com/emilk/egui) e [`xdvdfs`](https://github.com/antangelo/xdvdfs).

## Download

Para usar no Windows sem precisar instalar Rust, baixe o executável pronto na página de Releases:

- 👉 **[Baixar última versão (`xiso-xbox-windows-x86_64.exe` ou `.zip`)](https://github.com/alexdzindzik/Xiso-xbox/releases/latest)**

Basta baixar o `.exe` e executar diretamente.

## Formatos suportados

- **Raw XISO**
- **Redump Xbox Clássico (XGD1)**
- **Redump Xbox 360 (XGD2 e XGD3)**

## Recursos

- **Extrair e Explorar**:
  - Detecção automática do formato e offset da imagem.
  - Árvore interativa com busca/filtro, checkboxes por pasta/arquivo e tamanho calculado.
  - **Extrair Tudo** ou **Extrair Selecionados**, com criação opcional de subpasta e proteção contra *path traversal*.
- **Criar / Converter XISO**:
  - **Pasta de jogo → XISO**: empacota um diretório extraído em uma imagem XISO.
  - **ISO Redump / XDVDFS → XISO limpa**: converte diretamente sem precisar extrair para o disco antes.
- **Fila em Lote**:
  - Adicione múltiplas imagens para extrair ou converter em sequência.
- **Experiência na interface**:
  - Suporte a **arrastar e soltar** (arquivo único, pasta ou vários arquivos).
  - Filtro opcional para ignorar a pasta `$SystemUpdate`.
  - Progresso em tempo real (MB/s), cancelamento seguro com remoção de arquivos incompletos e log de atividades.

## Pré-requisitos

- [Rust e Cargo](https://rustup.rs/) instalados.

## Como compilar e executar

```bash
# Executar em modo release
cargo run --release

# Gerar apenas o executável (target/release/xiso-xbox.exe)
cargo build --release

# Rodar os testes de integração
cargo test
```
