// Brazilian Portuguese copy. The app itself is in English, so widget names,
// layout names and setting labels stay in English to match what users see.
// Strings that end in `Html` are trusted HTML rendered with set:html.
import { ISSUES_URL, STREAMING_GUIDE_PATH } from "../lib/site";
import type { Dict } from "./en";
import { localizePath } from "./locales";

const guide = localizePath(STREAMING_GUIDE_PATH, "pt-br");

export const ptBr: Dict = {
  meta: {
    homeTitle: "Slipstream: overlays nativos para iRacing",
    homeDescription:
      "Uma suíte de overlays gratuita para iRacing que roda nativamente no Windows: cronômetro de volta, classificação, relative, combustível, radar e mais, quase sem custo para o seu FPS.",
    guideTitle: "Streaming e VR · Slipstream",
    guideDescription:
      "Mostre os overlays do Slipstream na sua live pelo OBS ou dentro do headset de VR com o OpenKneeboard.",
  },
  common: {
    skip: "Pular para o conteúdo",
    homeLabel: "Página inicial do Slipstream",
    githubLabel: "Slipstream no GitHub",
    download: "Baixar",
    tagline: "Suíte de overlays para iRacing",
    languageLabel: "Idioma",
    mainNav: "Principal",
  },
  nav: { widgets: "Widgets", performance: "Desempenho", install: "Instalar", faq: "Perguntas" },
  hero: {
    eyebrow: "Suíte de overlays para iRacing",
    title1: "Desempenho nativo.",
    title2: "Informação pronta para a corrida.",
    lede: "O Slipstream coloca seus tempos de volta, a classificação, o relative, o combustível e muito mais por cima do iRacing. Ele roda nativamente no Windows, sem um navegador escondido por baixo como muitos overlays usam, então gasta muito pouco do seu processador, da sua memória e da sua placa de vídeo.",
    download: "Baixar para Windows",
    source: "Ver o código-fonte",
    releaseDefault: "Gratuito para Windows 10 e 11. Versão de prévia.",
    trust: [
      "Gratuito e de código aberto",
      "Roda nativamente no Windows",
      "Lê só a telemetria oficial do iRacing",
      "Sem conta, sem rastreamento",
    ],
  },
  hud: {
    aria: "Exemplo de widgets do Slipstream: cronômetro de volta, classificação, mapa da pista, marcha e velocidade, e uma barra de RPM",
    lap: "Volta",
    standings: "Classificação",
    track: "Pista",
    leader: "Líder",
    you: "Você",
    rpm: "RPM",
    unit: "km/h",
  },
  widgets: {
    eyebrow: "Widgets",
    title: "Quinze widgets, do jeito que você quiser",
    lede: "Arraste, redimensione e encaixe os widgets no modo de edição. Comece pelo layout Broadcast, Minimal ou Endurance e mude o que quiser.",
    groups: [
      {
        title: "Pilotagem",
        icon: "gauge",
        items: [
          ["Lap Timer", "Volta atual, melhor, última e prevista, com delta ao vivo."],
          ["Input Trace", "Acelerador, freio e volante nos últimos segundos."],
          ["Tachometer", "Barra de RPM com os pontos de troca de cada carro."],
          ["Radar Bars", "Um aviso na lateral da tela quando há um carro do seu lado."],
          ["Flags", "A bandeira que está valendo, assim que o iRacing informa."],
        ],
      },
      {
        title: "Corrida",
        icon: "flag",
        items: [
          ["Standings", "Multiclasse, com licença, iRating, diferenças e quem está nos boxes."],
          ["Relative", "Os carros perto de você na pista, marcados quando você vai dar ou tomar volta."],
          ["Session Header", "Tipo de sessão, tempo restante, voltas e incidentes."],
          ["Track Map", "A posição de cada carro no circuito."],
          ["Weather", "Temperatura da pista e do ar, umidade e vento."],
        ],
      },
      {
        title: "Estratégia e ferramentas",
        icon: "fuel",
        items: [
          ["Fuel Calculator", "Consumo por volta, voltas restantes, quanto abastecer e a janela de pit."],
          ["Pitlane Helper", "Limite de velocidade e a distância até o seu box."],
          ["Custom dash", "Monte o seu próprio DDU com blocos e regras de cor."],
          ["Telemetry Inspector", "Todos os valores que o iRacing publica, ao vivo."],
          ["Garage Cover", "Esconde a tela de setup de quem assiste à sua live."],
        ],
      },
    ],
    features: [
      {
        icon: "layers",
        title: "Perfis",
        text: "Tenha um layout para cada tipo de sessão e cada carro. O Slipstream troca entre eles sozinho, ou você usa um atalho. Cada perfil é um arquivo que você pode compartilhar.",
      },
      {
        icon: "play",
        title: "Replay",
        text: "Abra um arquivo de telemetria salvo do iRacing (.ibt) e dê play, pause ou avance. Os widgets se comportam como na pista.",
      },
      {
        icon: "broadcast",
        title: "Streaming",
        text: "Uma janela separada para o OBS, com layout próprio. Quem assiste vê o layout Broadcast completo enquanto você pilota com o Minimal.",
      },
      {
        icon: "vr",
        title: "VR",
        text: "Cada overlay é uma janela comum, então o OpenKneeboard consegue mostrá-lo dentro do seu headset.",
      },
    ],
  },
  performance: {
    eyebrow: "Desempenho",
    title: "Leve para o seu PC",
    lede1:
      "Muitos overlays são pequenas páginas web, e cada um roda dentro da sua própria cópia de um navegador. Cada cópia consome memória e processador do mesmo PC que roda o iRacing.",
    lede2:
      "O Slipstream é um programa nativo do Windows, sem navegador nenhum por dentro. Ele desenha todos os widgets na placa de vídeo, em uma única camada transparente por monitor, então adicionar widgets quase não aumenta o trabalho.",
    footnote:
      "Estas são as metas para a versão 1.0, e testes automáticos medem cada uma delas a cada mudança. A primeira medição da camada de overlay deu cerca de 0,29 ms por quadro em 1440p.",
    stats: [
      ["Custo no FPS", "≤ 1%", "em média, com o layout Broadcast"],
      ["Tempo de placa de vídeo", "≤ 0,5 ms", "por quadro, todos os widgets em 1440p"],
      ["Memória", "≤ 150 MB", "para o app inteiro"],
      ["Processador", "≤ 1%", "do total da sua CPU"],
      ["Atraso", "≤ 1 quadro", "do simulador até a tela, a 60 Hz"],
      ["Download", "≤ 25 MB", "e as atualizações baixam só o que mudou"],
    ],
  },
  safety: {
    eyebrow: "Sua conta",
    title: "Seguro para usar com o iRacing",
    lede: "O Slipstream lê a telemetria que o iRacing disponibiliza pelo SDK oficial, os mesmos dados que todo app de telemetria usa. Ele nunca altera o simulador, a memória dele ou os arquivos dele.",
    checksHtml: [
      "Só acessa a internet para procurar atualizações, o que você pode desligar, e para enviar relatórios de erro, que ficam desligados até você ligar.",
      "Nunca registra nem envia nomes de pilotos ou IDs de cliente do iRacing.",
      "Guarda suas configurações e logs no seu PC, em <code>%APPDATA%\\Slipstream</code>.",
    ],
  },
  install: {
    eyebrow: "Instalar",
    title: "Baixe o Slipstream",
    lede: "Os downloads vêm do GitHub Releases. O instalador não pede permissão de administrador e mantém o Slipstream atualizado.",
    recommended: "Recomendado",
    installerTitle: "Instalador",
    installerText: "Execute e o Slipstream abre na bandeja do sistema. As atualizações são instaladas pelo próprio app.",
    installerButton: "Baixar instalador",
    wingetTitle: "winget",
    wingetText: "O gerenciador de pacotes do próprio Windows. Abra um terminal e rode:",
    wingetCopy: "Copiar o comando do winget",
    wingetNote: "Disponível quando sair a primeira versão estável.",
    portableTitle: "Zip portátil",
    portableTextHtml:
      "Nada para instalar e sem atualização automática. Descompacte em qualquer pasta e execute o <code>Slipstream.exe</code>.",
    portableButton: "Baixar zip",
    buildTitle: "Compile você mesmo",
    buildTextHtml:
      'Para desenvolvedores, com o <a href="https://rustup.rs/">Rust</a> instalado. Também compila no macOS e no Linux para reproduzir telemetria gravada.',
    buildCopy: "Copiar os comandos de compilação",
    mockNoteHtml:
      "Adicione <code>-- --mock</code> no fim da última linha para testar com dados de exemplo, sem o iRacing.",
    steps: [
      ["Deixe o iRacing em janela sem bordas", "Nas opções gráficas do iRacing, escolha janela sem bordas (borderless). Os overlays não aparecem sobre tela cheia exclusiva."],
      ["Abra o Slipstream", "Ele fica na bandeja do sistema e mostra seus widgets quando você entra no carro."],
      ["Monte a sua tela", "Abra o modo de edição pelo ícone na bandeja, escolha um layout e coloque os widgets onde quiser."],
    ],
    requirementsHtml:
      "<strong>Requisitos:</strong> Windows 10 (22H2) ou Windows 11, 64 bits. As primeiras versões podem ainda não ter assinatura digital, então o Windows SmartScreen pode mostrar um aviso. Clique em <em>Mais informações</em> e depois em <em>Executar assim mesmo</em>.",
  },
  faq: {
    eyebrow: "Dúvidas",
    title: "Perguntas frequentes",
    items: [
      {
        q: "Vai derrubar o meu FPS?",
        aHtml:
          "Muito pouco. O Slipstream roda como um programa nativo do Windows e desenha na placa de vídeo, sem nenhum navegador por baixo. A meta para a versão 1.0 é usar menos de 1% do seu FPS com o layout Broadcast completo.",
      },
      {
        q: "É gratuito mesmo?",
        aHtml: "Sim. Não tem assinatura, plano pago nem conta. O código é aberto, sob a licença MIT.",
      },
      {
        q: "Pode dar problema com a minha conta do iRacing?",
        aHtml:
          "Ele lê a telemetria oficial do iRacing, como qualquer outro app de telemetria, e nunca altera nada no simulador.",
      },
      {
        q: "Em que estágio está o projeto?",
        aHtml:
          "É uma prévia. Os quinze widgets, o editor de layout, os perfis, o replay e a janela de stream funcionam, mas ainda precisam ser testados em corridas ao vivo, e ainda não existe versão estável.",
      },
      {
        q: "Funciona no Mac ou no Linux?",
        aHtml:
          "O iRacing roda no Windows, então os overlays também. Desenvolvedores podem compilar o Slipstream no macOS ou no Linux e reproduzir telemetria gravada.",
      },
      {
        q: "Dá para mostrar na minha live?",
        aHtml: `Dá. Ligue o stream canvas nas configurações e adicione-o no OBS como fonte de Captura de Janela. O <a href="${guide}">guia de streaming e VR</a> explica o passo a passo.`,
      },
      {
        q: "Onde eu reporto um bug?",
        aHtml: `Abra uma issue no <a href="${ISSUES_URL}">GitHub</a>. Sugestões também são bem-vindas por lá.`,
      },
    ],
  },
  oss: {
    eyebrow: "Código aberto",
    title: "Feito de forma aberta",
    text: "Qualquer pessoa pode ler o código, reportar um bug ou sugerir uma mudança no GitHub. Você não precisa do iRacing para ajudar: todos os widgets rodam com telemetria gravada.",
    github: "Ver no GitHub",
    releases: "Todas as versões",
  },
  footer: {
    source: "Código-fonte",
    releases: "Versões",
    changelog: "Novidades",
    bug: "Reportar um bug",
    legalHtml:
      'O Slipstream é um projeto independente para iRacing. Ele não tem vínculo com a iRacing.com Motorsport Simulations nem é endossado por ela. O design dos widgets segue o <a href="https://github.com/tariknz/irdashies">irDashies</a> (MIT). O Slipstream é distribuído sob a licença MIT.',
  },
  guide: {
    back: "← Voltar para o Slipstream",
    onThisPage: "Nesta página",
    eyebrow: "Guia",
    stuckHtml: `Travou em algum passo? <a href="${ISSUES_URL}">Abra uma issue no GitHub</a> e conte o que está vendo.`,
  },
};
