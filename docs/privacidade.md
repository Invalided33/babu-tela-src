# Privacidade e segurança das conversas

O Babu Tela cifra o conteúdo das mensagens e anexos antes do envio. Os computadores autorizados guardam as chaves para lê-los. Contas, permissões, presença e entrega dependem do Worker. A proteção se aplica de forma diferente ao conteúdo, aos dados necessários para entregá-lo e às conexões feitas com serviços de terceiros.

## Quem recebe quais dados

| Destino | Dados que recebe |
| --- | --- |
| Worker e Durable Object | Conta e ID do Google, e-mail, nome, foto, status, amizades, bloqueios, servidores com a cor e os apelidos dos membros, canais, cargos e membros. Para encaminhar mensagens, o servidor conhece remetente, conversa, horário, tamanhos aproximados e contagens de anexos e reações. Nos quadros de tarefas, conhece quantas colunas e tarefas existem, a ordem delas, a coluna de cada tarefa, os tamanhos aproximados e quem mudou cada item e quando. Também recebe eventos de presença, participação nas chamadas (nas conversas diretas, também quem ligou e quem recusou), pedidos de arquivos diretos, favoritos do GIPHY e, quando ativado, o indicador de digitação. |
| R2 | Bytes cifrados dos anexos de mensagens, com tamanho preenchido e nome genérico. Outros objetos, como avatares, imagens de servidores, listas de emoji e instaladores, são distribuídos para exibição ou download. |
| Participantes de uma conversa ou chamada | Conteúdo destinado a eles, incluindo os arquivos que podem baixar. Na música, os participantes recebem o link, o título, a fila e o áudio compartilhado pelo DJ. Numa conexão WebRTC direta, cada ponta também pode conhecer o IP da outra. |
| Moderação | Quem denunciou, qual mensagem e o motivo escrito da denúncia. A leitura do conteúdo cifrado depende das chaves de quem já podia ler o canal. |
| Cloudflare e relé TURN | Dados de conexão, como endereço IP, duração e volume de tráfego. A mídia e os dados WebRTC continuam cifrados durante o encaminhamento pelo relé. O Worker é publicado com os registros de requisições desativados pelo xtask. |
| Serviços externos | Google recebe o login. GIPHY recebe consultas, imagens solicitadas e eventos de interação associados a um identificador derivado da conta. Ao usar música, o Deezer recebe o texto das buscas por nome e o pedido de **Em alta**, e entrega as capas, o YouTube recebe a busca do vídeo e o pedido do áudio, GitHub fornece as ferramentas, e os provedores de mídia recebem as requisições feitas pelo PC que adiciona a faixa. |

Algumas escolhas ficam só no PC e não vão ao servidor: os servidores e canais silenciados, o que cada servidor avisa, os canais ocultos, o tema, os sons desligados e o volume de cada pessoa na chamada. [Preferências](../crates/app/src/prefs.rs)

## Aprovar outro computador

1. Entre com a conta Google no PC novo. O app cria uma chave temporária e mostra um código de 16 letras e números.
2. Em um PC com as chaves da mesma conta, abra **Aprovar um PC novo** e digite o código que aparece no novo. O computador antigo confere a chave pelo código e cifra o material para aquele destinatário.
3. Abra as conversas no PC novo. Ele já pode obter do servidor as sessões cifradas que a conta tem direito de abrir.

A sessão do login e as chaves ficam protegidas pela DPAPI do usuário do Windows. Se perder todos os computadores que têm as chaves, **Criar uma identidade nova** permite voltar a conversar. As mensagens cifradas para a identidade anterior ficam inacessíveis e os contatos recebem um aviso de mudança. Um computador comprometido enquanto a conta do Windows está aberta pode acessar o conteúdo que a pessoa consegue ler. [Aprovação de PC](../crates/app/src/e2e/provision.rs) · [Armazenamento de chaves](../crates/app/src/e2e/store.rs)

## Conferir contatos e membros

No perfil da outra pessoa, abra **Código de segurança** e compare os 60 dígitos por um canal independente. **Marcar como conferido** registra a verificação. A primeira identidade vista fica fixada. Se aparecer outra, o app avisa e aguarda a aceitação antes de enviar à nova chave.

Cada PC mantém uma cópia de um registro que encadeia, por SHA-256, as chaves publicadas e as versões do aplicativo. O tamanho e o hash dessa lista acompanham mensagens e sinalização. A comparação entre participantes pode revelar listas incompatíveis ou uma chave publicada em nome da própria conta. Essa comparação depende do contato entre os grupos que receberam listas diferentes. [Registro e comparação entre clientes](../crates/app/src/e2e/record.rs)

Num servidor, as assinaturas de entrada formam uma cadeia a partir do dono. Um convite assinado, a aprovação de um pedido ou a garantia de outro membro autoriza a entrega das chaves. Quando o convite inclui um segredo, compartilhe o link completo apenas com o destinatário. Para mostrar o cartão de um convite numa conversa, o app consulta o servidor só com o código, sem o segredo depois do ponto. A resposta traz o nome, a imagem e a cor do servidor, se ele é privado e quantos membros ele tem, no total e online. Quem usa o convite já veria isso ao entrar, ou ao pedir para entrar num servidor privado. A saída de um membro ainda depende da lista fornecida pelo servidor. Um servidor desonesto que mantenha um ex-membro nessa lista pode fazer com que ele continue a receber chaves. [Certificados de membros e convites](../crates/app/src/e2e/members.rs)

## Conteúdo e prazo das mensagens

- **Identidade e sessões.** A identidade Ed25519 assina as mensagens e a chave pública X-Wing da conta. O X-Wing combina X25519 com ML-KEM-768 para distribuir a chave de cada sessão aos leitores. A sessão de envio de cada PC muda quando os leitores mudam, após sete dias ou após 2.000 mensagens. O servidor entrega a cada conta sua cópia selada da chave. Para ler conversas permanentes mais tarde, as chaves correspondentes são preservadas. [Chaves e identidades](../crates/app/src/e2e/keys.rs) · [Sessões e envelopes](../crates/app/src/e2e/msg.rs)
- **Mensagens e reações.** O envelope protege texto, respostas, referências a figurinhas e dados dos anexos. Cada mensagem usa uma chave derivada por HKDF, com AES-256-GCM e assinatura do remetente. O tamanho é preenchido em faixas, com mínimo de 512 bytes. As reações incluem o emoji cifrado e uma marca por mensagem para contar reações iguais. Uma falha de autenticação pode aparecer como **Mensagem recusada**.
- **Mensagens de voz.** A gravação segue como um anexo cifrado, e a duração e o desenho do som vão dentro do envelope. O servidor não sabe que é uma mensagem de voz, mas o tamanho do arquivo cifrado deixa estimar a duração, já que o Opus a 32 kb/s gasta de 3 a 4 KB por segundo de gravação. Até o envio, a gravação fica sem cifra em `%LOCALAPPDATA%\Prosa\colados`, e o app a apaga quando o servidor confirma a mensagem ou quando ela é descartada. Nas mensagens temporárias, ela fica só na memória. [Gravação](../crates/app/src/voice/memo.rs)
- **Anexos.** Cada arquivo enviado ao R2 ganha uma chave própria, entregue dentro do envelope. A cifra autentica blocos de 64 KiB, a posição e o fim do arquivo. O destinatário pode salvar uma cópia decifrada. Abrir um anexo em um programa externo também pode deixar uma cópia em `%TEMP%\babutela-arquivos`. Nas mensagens temporárias, os anexos abrem só dentro do app. **Copiar imagem** coloca a imagem decifrada na área de transferência do Windows, que outros programas podem ler. Se o histórico ou a sincronização da área de transferência estiverem ativados no Windows, eles podem guardar uma cópia. [Cifra de arquivos](../crates/app/src/e2e/file.rs)
- **Quadros de tarefas.** Cada quadro tem uma chave aleatória de 32 bytes. O app de quem a cria ou repassa assina a chave e a sela com X-Wing para cada leitor, e só aceita uma cópia vinda de um membro do servidor. Assim, o servidor não lê a chave nem consegue inventar outra. Colunas, tarefas e nomes dos rótulos são envelopes AES-256-GCM com chave derivada por HKDF, preenchidos a no mínimo 512 bytes, assinados por quem salvou e presos ao quadro, ao item, ao tipo e à versão. O servidor não consegue mudar o conteúdo nem levar um envelope para outro item, mas decide a ordem das tarefas, a coluna de cada uma e as exclusões, e pode deixar de entregar a versão mais nova. Quando alguém que tinha a chave deixa de ler o quadro, o próximo editor que abre o quadro cria uma chave nova e sela tudo de novo com ela. Quem saiu continua com a chave antiga e com o que leu antes de sair. [Chave e envelopes do quadro](../crates/app/src/e2e/tasks.rs)
- **Mensagens temporárias.** Veja a seção abaixo.

### Mensagens temporárias

No relógio da conversa, escolha **1 dia**, **1 semana**, **1 mês** ou um tempo próprio de 1 minuto a 1 ano para as novas mensagens. Em conversas diretas, as duas pessoas podem mudar o prazo. Nos canais, a escolha cabe a quem tem permissão de gerenciar canais. O prazo vai assinado dentro do envelope. No vencimento:

- o app de cada pessoa tira a mensagem da tela e da memória, com a chave dos arquivos, a imagem e sua cópia cifrada no cache, o player e a notificação da central do Windows. Com a conversa na tela, a mensagem vira poeira: o app tira uma imagem da janela só na memória, fica com o pedaço da mensagem e o apaga com a poeira, em cerca de 2 segundos. Nada disso vai para o disco;
- o servidor apaga na mesma hora a mensagem, as reações, as denúncias e os arquivos no R2. Um alarme do Durable Object acorda o servidor para isso, mesmo sem ninguém usando o app.

Cada PC tem chaves X-Wing próprias para faixas de tempo: de 1 minuto (3 horas à frente), de 1 hora (3 dias), de 1 dia (100 dias) e de 1 semana (58 semanas). O PC publica a parte pública e apaga a parte secreta de cada faixa 2 minutos depois do fim dela. Quem envia sela a chave da sessão, para cada PC que lê, à chave da faixa em que a mensagem vence, na faixa mais curta que aquele PC publicou. A sessão só vale enquanto as mensagens vencem dentro dessa faixa. O servidor apaga cada cópia selada quando a chave da faixa dela some. Depois disso, a mensagem não abre mais, nem com uma cópia antiga do banco do servidor (o Cloudflare guarda 30 dias de recuperação do Durable Object), nem com o arquivo de chaves de um dos PCs junto. Isso vale até para quem tiver guardado a mensagem cifrada antes do prazo.

A chave some depois do vencimento com uma margem que depende da faixa:

| Prazo da conversa | Margem até a chave sumir |
| --- | --- |
| até 2 horas e meia | até 4 minutos |
| até 2 dias e meio | até 1 hora |
| até 90 dias | até 1 dia |
| até 1 ano | até 1 semana |

Um PC que fica desligado por mais tempo que as faixas curtas recebe numa faixa maior, com margem maior. Um PC desligado guarda suas chaves até o app abrir de novo, e então as vencidas somem antes de qualquer outra coisa. Um PC sem nenhuma faixa publicada, por estar com um app antigo ou fechado há mais de 30 dias, não recebe a chave, e o remetente vê um aviso com o nome de quem ficará sem acesso. [Faixas de tempo](../crates/app/src/e2e/keys.rs) · [Sessões seladas por PC](../crates/app/src/e2e/mod.rs) · [Limpeza no servidor](../crates/worker/src/state.rs)

O conteúdo de uma mensagem temporária não vai para o disco sem cifra. A notificação diz só **Mensagem temporária**. Imagens, vídeos e áudios abrem dentro do app e são decifrados na memória. Um vídeo maior que 512 MB não toca no app. Imagens coladas e mensagens de voz gravadas nessas conversas ficam só na memória até o envio. **Enviar direto** não aparece, porque o arquivo seria gravado no outro PC. Uma resposta não repete o texto da mensagem respondida. **Copiar imagem** fica fora do histórico e da nuvem da área de transferência do Windows. Os emoji usados ali não entram nos recentes.

O que o app não controla:

- o que alguém salvar com **Baixar**, copiar ou fotografar da tela antes do prazo;
- o arquivo de memória virtual e a hibernação do Windows, que podem levar trechos da memória do app para o disco;
- versões antigas do arquivo de chaves que o Windows ainda guarde em setores livres do disco ou em pontos de restauração. Elas continuam protegidas pela senha do Windows (DPAPI);
- as figurinhas, que cada PC baixa do GIPHY;
- as mensagens enviadas por apps anteriores à 0.14.10. Elas usam as chaves do dia, que somem 8 dias depois.

## IP, Tor e serviços externos

Em **Configurações → Dados e privacidade**, **Esconder meu IP** faz as novas conexões de chamada e transferência direta passarem pelo TURN. Os outros participantes veem o endereço do relé. Para deixar de enviar eventos de digitação, desligue **Mostrar quando estou digitando**.

**Conectar pelo Tor** reinicia o app e usa o Arti integrado. A API, o gateway WebSocket, o GIPHY e os downloads que usam o cliente HTTP do app passam pelo Tor. Chamadas e arquivos diretos usam TURN por TCP ou TLS através do Tor. A primeira conexão pode demorar. Se a conexão falhar, o app oferece a opção de abrir sem o Tor. O servidor continua identificando a conta autenticada. [Rede do aplicativo](../crates/app/src/net.rs) · [Tor](../crates/app/src/tor.rs)

O navegador usado em **Continuar com o Google** segue sua própria configuração de rede. O recurso **Música** também tem conexões próprias fora do Tor integrado. Ao abrir a janela de música, a consulta e o download das ferramentas podem acessar o GitHub. Ao abrir a janela, o app pede ao Deezer o que está em alta; ao abrir a página de um artista, álbum ou playlist, pede os dados dela; enquanto você digita, pede sugestões de artistas (depois de uma pausa na digitação); com a rádio ligada, pede a rádio do artista da música atual; ao buscar pelo nome, consulta o Deezer e, ao escolher uma música, o YouTube. A página **Letra** pede ao LRCLIB (`lrclib.net`) a letra da música que toca, com o artista, o título, o álbum e a duração. As capas da fila são baixadas por cada PC da chamada, e só de endereços do Deezer (`dzcdn.net`) ou do YouTube (`i.ytimg.com`): uma capa de outro endereço enviada por alguém da chamada é ignorada. Com **Conectar pelo Tor** ligado, os pedidos ao Deezer e ao LRCLIB e as capas passam pelo Tor; o vídeo e o áudio do YouTube, não. Ao adicionar um link do YouTube, o próprio app consulta o YouTube; o yt-dlp só é usado se o YouTube recusar esse caminho, e para o SoundCloud. Em todos os casos o app baixa a mídia. Esses serviços podem ver o IP de saída da conexão do DJ. As músicas curtidas, as playlists criadas, o histórico e o perfil ficam só neste PC, em `musica.json`, e não são enviados a ninguém. **Conectar YouTube** (desligado até a pessoa clicar) faz o yt-dlp ler a sessão do YouTube do navegador escolhido para buscar as músicas curtidas e os mixes da conta; isso se repete em **Atualizar** e uma vez por dia ao abrir o Início. A sessão não passa pelo app, não é guardada por ele e não vai para o servidor do Babu Tela; o que fica salvo são títulos, artistas, durações e links dos vídeos. Os nomes dos artistas mais curtidos são procurados no Deezer. **Desconectar** apaga esses dados. [Perfil do YouTube](../crates/app/src/music/youtube.rs) Se o YouTube pedir autenticação, o yt-dlp tenta usar uma sessão existente no Chrome, Edge, Firefox, Brave, Opera ou Vivaldi. O áudio entre participantes segue a conexão cifrada da chamada. [Ferramentas de música](../crates/app/src/music/ytdlp.rs) · [Busca no catálogo](../crates/app/src/music/catalog.rs) · [YouTube em Rust](../crates/app/src/music/innertube.rs) · [Leitura dos links](../crates/app/src/music/extractor.rs) · [Download da mídia](../crates/app/src/music/stream.rs)

## Chamadas, arquivos diretos e atualizações

As ofertas, respostas e candidatos do WebRTC são selados e assinados para o outro participante, com identificação da chamada ou do arquivo e janela de validade de dez minutos. Cada lado inclui um segredo aleatório de 32 bytes na descrição protegida. A implementação local de DTLS mistura o segredo combinado ao handshake ECDHE. Assim, a derivação das chaves da mídia e dos canais de dados também depende da sinalização protegida por X-Wing. As assinaturas de identidade e das atualizações usam Ed25519, um algoritmo clássico. [Sinalização](../crates/app/src/e2e/signals.rs) · [Integração DTLS](../crates/app/src/e2e/dtls.rs)

O atualizador verifica a entrada no registro de versões, o SHA-256 do instalador e as assinaturas Ed25519 de `latest.json`. O projeto pode exigir mais de um assinante por meio de `assinantes.txt`. Uma instalação confia nas chaves públicas incluídas no seu build. O registro permite conferir a publicação da versão, mas comprovar a correspondência binária com determinado código-fonte exige um build reproduzível. Essa verificação se aplica às atualizações do Babu Tela. As ferramentas de música têm verificação de download própria. [Verificação do instalador](../crates/app/src/update.rs) · [Assinatura de releases](../crates/xtask/src/signing.rs)
