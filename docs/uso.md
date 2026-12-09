# Usar o Babu Tela no Windows

## Entrar e retomar uma conversa

Escolha **Continuar com o Google**. O aplicativo abre o navegador padrão e recebe o retorno do login numa porta de uso temporário em `127.0.0.1`. O cliente usa PKCE, e o Worker troca o código de uso único pela identificação da conta. O Babu Tela identifica a pessoa pelo ID do Google, mesmo que o e-mail mude. O e-mail aparece para a própria pessoa em **Configurações → Conta**, escondido até ela clicar em **Mostrar**.

Na primeira entrada em outro PC, aprove o dispositivo em um computador que já tem as chaves da conta. Sem essa aprovação, as mensagens anteriores aparecem trancadas. [Como aprovar um PC e conferir identidades](privacidade.md#aprovar-outro-computador)

O instalador grava o app em `%LOCALAPPDATA%\Programs\BabuTela` e cria os atalhos para o usuário do Windows. Uma notificação do chat abre a conversa correspondente, inclusive quando é preciso iniciar o app. A cópia instalada verifica atualizações na abertura e a cada quatro horas enquanto está em uso. Quando a atualização está pronta, ela entra na próxima abertura ou ao clicar em **Reiniciar agora**. O instalador aceita a opção `/S` para instalação silenciosa. [Instalador](../crates/setup) · [Atualizador](../crates/app/src/update.rs)

## Conversas, emoji e figurinhas

Use uma conversa direta para falar com uma pessoa ou um canal de texto para falar com os membros de um servidor. Quem gerencia o servidor pode mudar sua imagem e controlar a entrada por convite e a aprovação dos pedidos. Digite **@** para procurar uma pessoa pelo nome ou nome de usuário. Uma mensagem aceita até 100 anexos e 100 mil unidades de texto UTF-16. Alguns emoji ocupam mais de uma unidade. Mensagens longas aparecem recolhidas até você abrir o texto inteiro.

O seletor de emoji pesquisa nomes e palavras-chave em português, inclusive sem acentos. Use o botão da mão para escolher um tom de pele. Em emoji com duas pessoas, o botão direito permite combinar os dois tons. Os emoji recentes ficam disponíveis no início do seletor. As listas vêm do Unicode e do CLDR por meio do servidor configurado. O app usa as fontes do Windows, as fontes incluídas para bandeiras e o Noto Color Emoji para completar a cobertura.

No seletor de figurinhas, escolha **Em alta**, pesquise ou abra **Favoritas**. A estrela salva uma favorita para a conta e um clique na imagem envia uma mensagem de figurinha. Os resultados e as animações vêm do GIPHY, que recebe as consultas e eventos de visualização, clique e envio. O conteúdo da mensagem com o ID da figurinha segue cifrado como o restante da conversa. [Detalhes sobre os dados compartilhados](privacidade.md#quem-recebe-quais-dados)

## Configurações

A engrenagem ao lado do seu nome, embaixo da lista de canais, abre **Configurações**. O menu à esquerda tem uma busca e as seções **Conta**, **Dados e privacidade**, **Notificações**, **Voz e vídeo**, **Aparência**, **Idioma** e **Sistema**. A seção aberta lista as suas partes logo abaixo dela, e um clique numa parte rola a página até lá. **Sair da conta** fica no fim do menu, e Esc ou o X fecham a página.

- **Conta.** Nome de exibição, foto, status e **Excluir conta**.
- **Notificações.** As notificações do Windows e os sons do app. Cada som pode ser desligado e ouvido no ▶.
- **Aparência.** A cor do fundo e a cor de destaque, das prontas ou uma personalizada. O app escurece um fundo claro demais para o texto continuar legível, e a prévia mostra uma mensagem nas cores escolhidas.
- **Sistema.** Abrir com o Windows, iniciar minimizado, minimizar para a bandeja, a versão com **Procurar atualizações** e as **Licenças**.

[Configurações](../crates/app/src/ui/settings.rs) · [Tema](../crates/app/src/theme.rs)

## Servidores, apelidos e notificações

O nome do servidor, no topo da lista de canais, abre o menu do servidor. Quem tem permissão vê **Convidar para o servidor**, **Config. do servidor**, **Criar canal** e **Criar categoria**. Todos veem **Config. de notificação**, **Editar perfil no servidor** e **Ocultar canais silenciados**, e quem não é o dono vê **Sair do servidor**.

- **Config. do servidor** ocupa a janela, com as seções à esquerda: **Visão geral** (nome, ícone e cor da faixa), **Membros** (busca, cargos, mensagem, expulsar e banir), **Cargos**, **Convites**, **Acesso** (entrada aberta ou com pedido, e os pedidos de entrada), **Banimentos** e **Denúncias**. Cada pessoa vê só as seções que as suas permissões alcançam. O dono exclui o servidor no fim do menu.
- **Editar perfil no servidor** dá a você um apelido que só vale naquele servidor. Ele aparece nas mensagens, na lista de membros, na lista da chamada e nos quadros da chamada. O servidor aceita uma troca de apelido por minuto para cada pessoa em cada servidor. **Voltar ao meu nome** tira o apelido.
- **Config. de notificação** escolhe o que o servidor avisa com som e notificação: **Todas as mensagens**, **Só @menções** (o padrão) ou **Nada**. Ali também dá para silenciar o servidor inteiro ou canais dele. Um servidor ou canal silenciado não mostra a marca de não lidas, mas as menções continuam contando.
- O botão direito num canal oferece **Marcar como lida**, **Silenciar canal** e, para quem gerencia canais, **Editar canal**. Na barra de servidores, o botão direito oferece **Marcar como lida**, **Silenciar servidor** e **Config. de notificação**.

Os silenciamentos, os níveis de notificação e os canais ocultos ficam só neste PC. O apelido e a cor do servidor ficam no servidor, como o nome de exibição. [Menus](../crates/app/src/ui/modals.rs) · [Configurações do servidor](../crates/app/src/ui/server_settings.rs) · [Rotas do servidor](../crates/worker/src/routes.rs)

## Quadros de tarefas

Um quadro de tarefas é um canal do servidor organizado em colunas de cartões, como o Planner num canal do Microsoft Teams. Quem gerencia canais cria um em **Criar canal**, escolhendo o tipo **Tarefas**, ou pelo **+** de uma categoria de quadros. Na primeira abertura, o app de quem pode editar cria a chave do quadro e a coluna **A fazer**.

- **Colunas e cartões.** Cada coluna mostra as tarefas abertas, e as concluídas ficam recolhidas em **Concluídas**, no fim dela. **Adicionar tarefa** põe a nova no alto da coluna e continua aberto para a próxima. **Adicionar nova coluna** cria outra no fim. O botão **⋯** da coluna renomeia, move para os lados ou exclui a coluna com as suas tarefas. Arraste um cartão para mudar a ordem ou a coluna. O círculo do cartão marca a tarefa como concluída, e o botão direito no cartão abre, conclui ou exclui a tarefa.
- **A tarefa.** Um clique no cartão abre o título, as pessoas atribuídas, os rótulos, a coluna, o progresso (**Não iniciada**, **Em andamento** ou **Concluída**), a prioridade (**Urgente**, **Importante**, **Média** ou **Baixa**), as datas de início e de conclusão, as observações e a lista de verificação. O app salva cada mudança sozinho, 0,8 s depois que você para de digitar. Se outra pessoa muda a mesma tarefa ao mesmo tempo, o app junta as duas mudanças campo a campo. Quando as duas mudam o mesmo campo, fica o valor de quem salvou por último.
- **Rótulos.** Cada quadro tem 25 rótulos coloridos. Os nomes dados em **Editar os nomes dos rótulos**, dentro de uma tarefa, valem para o quadro inteiro.
- **Agrupar e filtrar.** **Agrupar por** mostra as tarefas por **Coluna**, **Progresso**, **Prioridade**, **Prazo** ou **Responsável**. Os cartões só se arrastam no agrupamento por coluna. **Atribuídas a mim** deixa só as suas tarefas.
- **Avisos.** Quando alguém atribui uma tarefa a você, o quadro ganha a marca de não lidas e o app toca o som e mostra a notificação, como numa menção. **Não perturbe** e o nível **Nada** do servidor calam o aviso.

Edita as tarefas quem tem a permissão de enviar no canal, que num quadro se chama **Editar tarefas** em **Editar canal**. Os outros membros que veem o canal só leem o quadro. Quem entra no servidor depois recebe a chave do quadro do app de um membro que já a tem, assim que esse app estiver aberto, e até lá o quadro mostra **Esperando a chave do quadro**. Uma tarefa leva até 255 caracteres no título, 8.000 nas observações, 50 itens na lista e 20 pessoas. Um quadro leva até 200 colunas, 5.000 tarefas e 8 MiB cifrados. Os apps anteriores mostram o quadro como um canal de texto vazio que não aceita mensagens. [Quadro](../crates/app/src/ui/tasks.rs) · [Estado e salvamento](../crates/app/src/core/tasks.rs) · [Rotas do quadro](../crates/worker/src/tasks.rs)

## Enviar e baixar arquivos

| Modo | Onde os dados ficam | Quando quem enviou pode fechar o app |
| --- | --- | --- |
| Anexar à mensagem | O app cifra o arquivo em blocos e envia as partes ao R2. Nome, tipo e chave seguem dentro da mensagem cifrada. | Depois que a mensagem com o anexo for confirmada. O destinatário pode baixar em outro momento. |
| **Enviar direto** | O arquivo permanece no disco de quem envia. A mensagem contém os dados para verificar a cópia, e o destinatário baixa por WebRTC. | Tanto a origem quanto o destino precisam estar com o app aberto durante a transferência. O download pode continuar quando a origem voltar. |

O espaço disponível no servidor costuma limitar o tamanho de um anexo antes do máximo técnico do upload, cerca de 996 GB por objeto cifrado. Por padrão, todos os anexos da instância dividem uma cota de 10 GB. **Enviar direto** dispensa esse espaço no servidor. [Configuração da cota](operacao.md#configurar-uma-instância)

Na caixa de mensagem, **Ctrl+V** anexa os arquivos copiados no Explorador de Arquivos ou uma imagem copiada, como um recorte da Ferramenta de Captura, uma imagem do navegador ou um desenho do Paint. A imagem entra como um PNG com a data e a hora no nome. Se o conteúdo copiado também tiver texto, como células do Excel, o app cola o texto. A exceção é o endereço que alguns navegadores copiam junto com a imagem. **Ctrl+Shift+V** cola apenas o texto.

Para usar **Enviar direto**, anexe os arquivos e marque a opção embaixo da lista antes de enviar. Ela vale para todos os anexos daquela mensagem. O app calcula os hashes antes de disponibilizar o arquivo e verifica cada pedaço que chega. Mantenha o original no mesmo lugar até terminar de compartilhar. O cartão permite pausar, continuar ou cancelar o download, e mostra se os PCs estão usando o relé. Quem enviou pode interromper a distribuição com **Parar de compartilhar** ou apagando a mensagem.

Numa conexão direta, a velocidade depende do upload de quem envia e do download de quem recebe. A transferência mantém a velocidade da linha mesmo com perdas ocasionais de pacotes, comuns no Wi-Fi e em rotas longas. Pelo relé, o app não limita a velocidade. O TURN da Cloudflare deixa passar rajadas por alguns segundos e depois descarta o que passa do limite de cada conexão, e o controle de congestionamento se ajusta. Num teste com os dois PCs pelo relé, 1000 MB passaram a cerca de 19 MB/s. Em uma de oito tentativas, a Cloudflare cortou a conexão no meio da rajada, e o app retomou do último pedaço conferido cerca de 30 s depois. [Medições](../build/medidas/rele-sem-teto.md) Os totais de cada transferência ficam em `medidas.log`, na pasta dos arquivos diretos. O arquivo mostra a velocidade, o caminho usado, o tempo de ida e volta, as perdas e se a espera foi pela rede ou pelo disco.

**Baixar** abre um diálogo para escolher o destino. Durante a transferência, o app grava um arquivo com o sufixo `.parcial` e só atribui o nome escolhido depois da conferência. No envio direto, os pedaços já verificados podem ser retomados. O Windows recebe a marca de arquivo vindo da internet. Ao terminar, use **Abrir** ou **Mostrar na pasta**.

Para usar uma imagem da conversa em outro programa, passe o mouse sobre ela e clique no botão de copiar, ou clique nela com o botão direito e escolha **Copiar imagem**. O app coloca a imagem decifrada na área de transferência do Windows, com a transparência, pronta para colar com Ctrl+V. [Área de transferência](../crates/app/src/clip.rs)

Para uma mensagem de voz, clique no microfone no fim da caixa de mensagem. A gravação começa na hora, com o tempo e o som aparecendo enquanto você fala. O quadrado para a gravação, para você ouvir antes de enviar, e um clique no desenho do som toca a partir daquele ponto. A seta envia, mesmo com a gravação ainda em andamento, e a lixeira descarta. Uma gravação vai sozinha numa mensagem, como resposta quando você está respondendo a alguém, e o texto que estava na caixa continua lá. O som do microfone passa pela supressão de ruído escolhida em **Voz e vídeo** e pelo ganho automático, como numa chamada. Uma gravação dura de 1 segundo a 15 minutos. No limite, ela para sozinha e espera o envio. Durante uma chamada não dá para gravar, porque o microfone está com ela. Se você mudar de conversa ou entrar numa chamada enquanto grava, a gravação para e fica esperando na conversa em que começou.

A mensagem de voz vai como um anexo de áudio Ogg Opus, mono, a 32 kb/s, com a duração e o desenho do som dentro da mensagem cifrada. Na conversa, ela aparece com o botão de tocar, o desenho do som, que se preenche conforme toca, a duração e o download. Versões anteriores do app a mostram como um anexo de áudio comum. [Gravação](../crates/app/src/voice/memo.rs) · [Na caixa de mensagem](../crates/app/src/core/memo.rs) · [Na tela](../crates/app/src/ui/memo.rs)

Os anexos de áudio tocam na conversa enquanto chegam e são decifrados em memória. O vídeo cifrado é baixado e decifrado em uma pasta temporária para o Media Foundation do Windows. O app apaga essa cópia ao fechar o player. O suporte a formatos de vídeo depende dos codecs instalados. [Transferência direta](../crates/app/src/direct) · [Uploads no Worker](../crates/worker/src/files.rs) · [Reprodução de mídia](../crates/app/src/media)

## Chamar, compartilhar e apresentar

Em **Configurações → Voz e vídeo**, escolha o microfone, a saída de áudio e a supressão de ruído, e em **Transmissão**, a qualidade e se o áudio do PC vai junto. A opção **IA** usa o DPDFNet no próprio PC e descansa quando o microfone passa 3 segundos captando só o ruído do ambiente. A voz também passa por cancelamento de eco e ganho automático. Na chamada, o botão direito sobre uma pessoa abre o menu dela. **Mensagem** abre a conversa direta com ela, e os controles abaixo ajustam neste PC o volume da voz e, separadamente, o som da transmissão.

- **Tela ou janela.** Abra **Compartilhar**, escolha a origem e a qualidade. **Compartilhar o áudio** vem marcado. Para uma tela inteira, ele captura o som do PC, excluindo o Babu Tela para evitar eco. Para uma janela, captura o áudio do programa e de seus processos filhos quando o Windows permite. Se minimizar a janela compartilhada, quem assiste fica com a última imagem capturada até você restaurá-la. Conteúdo protegido pelo Windows pode aparecer preto. Para poupar a placa de vídeo e o processador, quem compartilha não vê a própria tela. **Assistir transmissão**, no seu quadro, mostra a prévia, e **Parar de assistir**, sobre ela, esconde de novo. A escolha vale para os próximos compartilhamentos até você fechar o app. Na tela de outra pessoa, **Parar de assistir** faz a imagem e o som dela pararem de chegar.
- **Apresentação.** Selecione um arquivo PowerPoint (`.pptx` ou `.ppsx`) ou PDF. O app do apresentador renderiza cada slide e distribui as imagens pelo canal de dados da chamada. O público pode ampliar um slide, navegar por conta própria e usar **Voltar ao apresentador**. As notas e a prévia do próximo slide ficam com o apresentador. No PowerPoint, as entradas por clique aparecem em etapas, sem reproduzir o movimento dos efeitos. Um PDF tem uma imagem por página.
- **Anotação.** Abra **Anotar** na tela ampliada ou no slide para desenhar sobre a imagem. Quem compartilha escolhe em **Quem pode anotar** se todos participam e pode limpar as marcas. Cada pessoa também pode limpar as próprias anotações.

A voz e o som compartilhado usam faixas Opus separadas. O vídeo usa H.264 e, no compartilhamento de tela, pode usar AV1 quando a placa de quem envia e os participantes permitem. Cada par de pessoas mantém uma conexão WebRTC. Se a conexão direta falhar, os pacotes cifrados podem passar pelo TURN. A taxa de voz e o tamanho dos pacotes variam com a quantidade de pessoas, e o app pede miniaturas ou imagens maiores conforme o que cada participante vê. O envio de vídeo consome mais upload à medida que o grupo cresce. [Captura e transporte](../crates/app/src/voice) · [Apresentações](../crates/app/src/slides)

## Música na chamada

1. Abra a janela de música pelo player da barra lateral (ou, numa chamada, pelo botão ▶). Ela abre por cima do app e some ao clicar fora dela ou com Esc; a música continua. Fora de uma chamada, a música toca só neste PC, pela mesma saída de som dos avisos do app; ao entrar numa chamada, ela para e a chamada tem a fila dela. Na primeira abertura, o app prepara duas ferramentas baixadas do GitHub, yt-dlp e QuickJS-NG, que ficam de reserva.
2. A janela funciona como um app de música (YouTube Music, Deezer, Spotify). À esquerda ficam **Início**, **Buscar** e **Sua biblioteca**; no meio, a página aberta, com **‹ ›** para voltar e avançar; à direita, o player e a fila.
   - **Início (Para você)**: as músicas tocadas recentemente, os mixes que o YouTube faz para você, músicas e artistas parecidos com os do seu perfil, e as suas curtidas do YouTube. Sem perfil, o Início mostra como montar um.
   - **Em alta**: o que está em alta no Deezer (músicas, álbuns, artistas e playlists).
   - **Perfil**: os artistas de que você gosta (busque e clique para adicionar, ou use **Adicionar ao perfil** na página do artista) e o botão **Conectar YouTube**. Ele lê as músicas que você curtiu no YouTube e os mixes do YouTube para a sua conta pelo navegador em que você já está logado (Brave e Firefox funcionam abertos; Chrome e Edge, só fechados, e às vezes nem assim). Os artistas mais curtidos entram no perfil. Os mixes são atualizados uma vez por dia, ao abrir o Início, e há **Atualizar** e **Desconectar**.
   - **Buscar**: digite uma música ou um artista e tecle Enter. Os resultados vêm separados em **Tudo**, **Músicas**, **Artistas**, **Álbuns** e **Playlists**. Enquanto você digita, o campo sugere artistas: **Tab** completa o nome, e clicar num artista abre a página dele. Também dá para colar um link de YouTube, YouTube Music, youtu.be ou SoundCloud e clicar em **Adicionar**.
   - **Páginas**: a de um artista mostra as músicas populares, a discografia, artistas parecidos e o botão **Iniciar rádio**. A de um álbum ou de uma playlist do Deezer tem **Tocar**, **Aleatório**, **Adicionar tudo à fila** e **Salvar como playlist**. O nome do artista e o do álbum, em qualquer música, levam à página deles.
   - **Músicas**: clicar numa música toca ela e as seguintes da lista, como nos apps de música; clicar de novo na que está tocando pausa. O **⋯** de cada música (ou o botão direito) oferece **Tocar agora**, **Tocar a seguir**, **Pôr na fila**, **Curtir**, **Adicionar à playlist**, **Ir para o artista**, **Ir para o álbum** e **Iniciar rádio**.
   - **Sua biblioteca**: **Músicas curtidas** (o coração), **Tocadas recentemente** e as playlists criadas no **+**, que podem ser renomeadas, reordenadas e excluídas (o segundo clique em **Excluir** confirma). A biblioteca fica só neste PC, em `musica.json` na pasta do app.
   - **Player**: anterior (volta ao começo se a música já passou de 3 segundos), tocar/pausar, próxima, **Aleatório**, **Repetir** (desligado, tudo, esta música), o coração e a barra de tempo, que aceita clique ou arraste para pular a um ponto da música. Com a **Rádio** ligada, quando só resta a música atual na fila, entra uma parecida. Na fila, um clique toca a música na hora, arrastar muda a ordem e **Limpar** tira o que vem depois.
   - **Navegar por gêneros**, em **Buscar**, abre o que está em alta em cada estilo. O **Flow** toca sem parar uma seleção para um momento (Animado, Festa, Calmo, Acústico, Foco, Na bad, Viagem), tirada das rádios do Deezer. **Seguir**, na página de um artista, põe os lançamentos do último ano dele em **Lançamentos dos seus artistas**. **Letra** mostra a letra da música que toca, linha a linha quando o LRCLIB tem os tempos.
   - O player da barra lateral tem anterior, tocar/pausar e próxima; clicar na capa ou no nome abre a janela.
3. Use **Pausar**, **Tocar** ou **Pular** para controlar a faixa atual, na janela ou no player da barra lateral. A lixeira retira uma faixa da fila. Qualquer participante pode usar esses controles. Quem adicionou a faixa atua como DJ e seu PC envia o áudio estéreo pela chamada. Se essa pessoa sair, suas faixas saem da fila. O próximo participante com uma faixa na fila assume a reprodução.

| Controle | Efeito |
| --- | --- |
| **Volume para todos** (0 a 100%) | Altera o nível da música enviada pelo DJ. Quem entrar depois recebe o ajuste junto com o estado da fila. |
| **Volume só para mim** (0 a 200%) | Ajusta a reprodução neste PC e fica salvo para as próximas chamadas. Enquanto a música toca, o som da tela compartilhada pelo DJ também recebe esse ajuste, pois ambos chegam pela mesma faixa. |

O servidor do Babu Tela não armazena as músicas nem a fila. O DJ obtém a mídia pela conexão do próprio PC e envia o áudio aos demais. A fila termina quando a última pessoa sai. A disponibilidade depende do serviço de origem. O áudio do YouTube é lido pelo próprio app, sem o yt-dlp. Se o YouTube recusar esse caminho, o app passa para o yt-dlp; se o YouTube exigir login, o yt-dlp tenta usar os cookies de sessão dos navegadores compatíveis no PC do DJ. O guia de privacidade explica quais conexões usam o Tor. [Privacidade da música e do login](privacidade.md#ip-tor-e-serviços-externos)

As ferramentas ficam em `%USERPROFILE%\.babutela\yt-dlp`. O app confere o SHA-256 do pacote do yt-dlp com o publicado na mesma release e o SHA-256 do QuickJS-NG com o valor fixado no código. Ao usar o recurso, verifica a versão do yt-dlp com intervalo de 24 horas e pode aproveitar a cópia instalada se a consulta ao GitHub falhar. [Fila, extração e reprodução](../crates/app/src/music)

## Dados no computador

| Local padrão | Conteúdo |
| --- | --- |
| `%APPDATA%\Prosa` | Configurações (`settings.json`), preferências (`prefs.json`), sessão protegida (`session.bin`), chaves e registro de identidades por conta. O nome da pasta vem da versão antiga do app. |
| `%APPDATA%\Prosa\cache` e `%APPDATA%\Prosa\tor` | Imagens em cache, arquivos de emoji e, ao usar Tor, dados locais do Arti. O cache conserva as imagens cifradas como vieram do servidor. |
| `%LOCALAPPDATA%\Prosa\direto` | Índice dos arquivos compartilhados por este PC, dos downloads diretos e de seu progresso, e as medidas de cada transferência (`medidas.log`, até 512 KB, mais uma cópia anterior). |
| `%LOCALAPPDATA%\Prosa\colados` | Imagens coladas com Ctrl+V e mensagens de voz gravadas, sem cifra, à espera do envio. O app apaga cada uma quando a mensagem chega ao servidor, quando o anexo é retirado ou quando a gravação é descartada. Uma imagem colada e enviada direto fica disponível por 30 dias. Depois desse prazo, o app apaga as que sobraram. |
| `%LOCALAPPDATA%\Prosa\updates` | Instalador preparado para atualização e seu estado de verificação. |
| `%TEMP%\babutela-arquivos` e `%TEMP%\babutela-midia` | Cópias decifradas de anexos abertos em outros programas e de vídeos em reprodução, respectivamente. |

O endereço do servidor vem do build (`BABUTELA_SERVER_URL`). Quem usa uma instância própria pode definir `serverUrlOverride` em `settings.json`. As preferências incluem idioma, tema, sons desligados, qualidade do vídeo, dispositivos de áudio, volume local da música, ajustes por participante, servidores e canais silenciados, o que cada servidor avisa, pasta de download e opções de privacidade. [Configurações](../crates/app/src/shell.rs) · [Preferências](../crates/app/src/prefs.rs)
