//! UI strings in Spanish, English, and Portuguese (PT-BR), plus locale-aware number and date formatting.
//! Language comes from `ICOPIA_IDIOMA` (`es`/`en`/`pt`), `Config.language`, or the OS UI language.
use std::cell::Cell;
use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Idioma {
    Es,
    En,
    Pt,
}

impl Idioma {
    pub fn desde_codigo(s: &str) -> Option<Idioma> {
        match s.trim().to_lowercase().get(..2) {
            Some("es") => Some(Idioma::Es),
            Some("en") => Some(Idioma::En),
            Some("pt") => Some(Idioma::Pt),
            _ => None,
        }
    }

    pub fn codigo(self) -> &'static str {
        match self {
            Idioma::Es => "es",
            Idioma::En => "en",
            Idioma::Pt => "pt",
        }
    }

    /// Windows LANGID: primary language 0x0A = Spanish, 0x16 = Portuguese.
    pub fn desde_langid(id: u16) -> Idioma {
        match id & 0x3FF {
            0x0A => Idioma::Es,
            0x16 => Idioma::Pt,
            _ => Idioma::En,
        }
    }
}

/// Process-wide language override set from `Config.language` (0=Auto, 1=Es, 2=En, 3=Pt).
static OVERRIDE: AtomicU8 = AtomicU8::new(0);

/// Sets (or clears) the runtime UI language override so changing Settings applies immediately.
pub fn set_override(i: Option<Idioma>) {
    let v = match i {
        None => 0,
        Some(Idioma::Es) => 1,
        Some(Idioma::En) => 2,
        Some(Idioma::Pt) => 3,
    };
    OVERRIDE.store(v, Ordering::Relaxed);
}

thread_local! {
    static FORZADO: Cell<Option<Idioma>> = const { Cell::new(None) };
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetUserDefaultUILanguage() -> u16;
}

/// System UI language.
#[cfg(windows)]
fn idioma_del_sistema() -> Idioma {
    Idioma::desde_langid(unsafe { GetUserDefaultUILanguage() })
}

/// macOS and others: first preferred language (e.g. "es-ES", "pt-BR"); if unknown, English.
#[cfg(not(windows))]
fn idioma_del_sistema() -> Idioma {
    sys_locale::get_locale().and_then(|l| Idioma::desde_codigo(&l)).unwrap_or(Idioma::En)
}

fn detectar() -> Idioma {
    if let Some(i) = std::env::var("ICOPIA_IDIOMA").ok().and_then(|s| Idioma::desde_codigo(&s)) {
        return i;
    }
    // Library unit tests are written in Spanish, regardless of the machine's locale.
    if cfg!(test) {
        return Idioma::Es;
    }
    idioma_del_sistema()
}

pub fn idioma() -> Idioma {
    static GLOBAL: OnceLock<Idioma> = OnceLock::new();
    if let Some(i) = FORZADO.with(|f| f.get()) {
        return i;
    }
    match OVERRIDE.load(Ordering::Relaxed) {
        1 => Idioma::Es,
        2 => Idioma::En,
        3 => Idioma::Pt,
        _ => *GLOBAL.get_or_init(detectar),
    }
}

/// Runs `f` with another language on this thread (for tests and screenshots).
pub fn con_idioma<R>(i: Idioma, f: impl FnOnce() -> R) -> R {
    let antes = FORZADO.with(|c| c.replace(Some(i)));
    let r = f();
    FORZADO.with(|c| c.set(antes));
    r
}

macro_rules! textos {
    ($($clave:ident => $es:expr, $en:expr;)*) => {
        /// UI string key.
        #[allow(non_camel_case_types)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum T { $($clave),* }

        impl T {
            pub const TODAS: &'static [T] = &[$(T::$clave),*];

            pub fn en(self, i: Idioma) -> &'static str {
                match (self, i) {
                    $((T::$clave, Idioma::Es) => $es, (T::$clave, Idioma::En) => $en,)*
                    (k, Idioma::Pt) => pt_text(k),
                }
            }
        }
    };
}

/// Exhaustive on purpose: a string without a Portuguese translation does not compile.
fn pt_text(k: T) -> &'static str {
    match k {
        T::IndVivo => "Copiando",
        T::IndAlDia => "Em dia",
        T::IndEspera => "Aguardando",
        T::IndPausa => "Em pausa",
        T::IndSesion => "Entrar",
        T::IndAtencion => "Precisa de atenção",
        T::IndError => "Erro",
        T::BotPausar => "Pausar backup",
        T::BotReanudar => "Continuar backup",
        T::BotRevisar => "Buscar fotos novas",
        T::BotSesion => "Entrar no iCloud",
        T::BotCarpeta => "Ver minhas fotos",
        T::BotLiberar => "Liberar espaço",
        T::FilaAhora => "Agora",
        T::FilaListado => "Última leitura do iCloud",
        T::FilaErrores => "Com problema",
        T::TabCopia => "Início",
        T::TabCuentas => "Contas",
        T::TabLiberar => "Liberar espaço",
        T::TabAjustes => "Ajustes",
        T::MetricsLabel => "Biblioteca",
        T::MetricsEmpty => "Busque fotos novas para ver sua biblioteca mês a mês.",
        T::MetricsDescription => "Sua biblioteca, mês a mês",
        T::MetricsInventory => "iCloud: {n} itens · Atualizado em {date}",
        T::MetricsLocal => "Neste PC: {saved}   ·   Apagados do iCloud pelo iCopy: {deleted}",
        T::MetricsScope => "Períodos selecionados",
        T::MetricsCounts => "{total} itens   ·   {saved} salvos   ·   {pending} pendentes",
        T::MetricsMonths => "Por mês (* selecionado)",
        T::LibDetenido => "Última atualização {hace}; estado sem confirmação",
        T::LibNadaBorrado => "Nenhuma exclusão confirmada",
        T::LibReintentar => "Confira Apagados recentemente no iCloud antes de tentar novamente",
        T::TabLogs => "Atividade",
        T::TabAyuda => "Ajuda",
        T::AsPlanVencido => "A revisão venceu",
        T::AsPlanVencidoTexto => "Passou tempo demais sem confirmação, e o iCloud ou o PC podem ter mudado. Nada foi apagado. Volte e revise novamente.",
        T::CuentasTitulo => "Contas",
        T::CuentasSub => "Uma pasta para cada conta, sem misturar nada.",
        T::CuentasVacio => "Adicione sua conta do iCloud para começar a salvar suas fotos.",
        T::CuentasActiva => "Em uso",
        T::CuentasUsar => "Usar esta",
        T::CuentasDestino => "Suas fotos são salvas em",
        T::CuentasSinDestino => "Escolha uma pasta",
        T::BotAnadirCuenta => "Adicionar conta",
        T::BotIniciarSesion => "Entrar",
        T::BotCerrarSesion => "Sair da conta",
        T::BotCambiarDestino => "Mudar pasta…",
        T::CuentasSyncTodas => "Fazer backup de todas as contas",
        T::LibTabTitulo => "Liberar espaço",
        T::LibTabSub => "Só sai do iCloud o que já está no seu PC.",
        T::LibTabListo => "Você pode liberar agora",
        T::LibTabListoCifras => "{n} itens verificados · {b}",
        T::LibTabNada => "Ainda não há nada para liberar. Aqui aparece o que já está no seu PC e tem mais de 30 dias.",
        T::LibTabOptDescargado => "Tudo que já está no PC",
        T::LibTabOptDescargadoSub => "Libera o máximo. Mantém os últimos 30 dias.",
        T::LibTabOptVideos => "Só os vídeos",
        T::LibTabOptVideosSub => "Muito espaço com poucos arquivos. As fotos continuam no iCloud.",
        T::LibTabDesglose => "{p} fotos ({pb}) · {v} vídeos ({vb})",
        T::LibTabDiasRestantes => "restam {d} dias",
        T::LibTabVerifInline => "Conferindo suas cópias: {p}% ({d} de {t})",
        T::AsLote => "Lote",
        T::AsLoteVal => "{cur} de {tot}",
        T::AsVelocidad => "Velocidade",
        T::AsRestante => "Tempo restante",
        T::AsLiberadoHastaAhora => "Liberado até agora",
        T::AsApplePausaBanner => "A Apple pediu uma pausa curta. Continuamos sozinhos em {d}; você não precisa fazer nada.",
        T::AsSegundoPlano => "Ocultar janela",
        T::AsAbrirIcloud => "Abrir iCloud Fotos",
        T::AsTopPeriodos => "Maiores períodos: {s}",
        T::LibTabOptPeriodos => "Só os períodos do seu backup",
        T::LibTabOptPeriodosSub => "Os que você escolheu em Ajustes: {p}",
        T::LibTabOpt6Meses => "Manter os últimos 6 meses",
        T::LibTabOpt6MesesSub => "O recente fica no iPhone; o mais antigo, no seu PC.",
        T::LibTabOpt1Anio => "Manter o último ano",
        T::LibTabOpt1AnioSub => "Doze meses à mão no iCloud; o mais antigo, no seu PC.",
        T::LibTabOptPersonal => "Escolher anos e meses",
        T::LibTabOptPersonalSub => "Você decide o que sai e o que fica.",
        T::LibTabSeguridad => "Conferimos cada cópia no PC antes de apagar. Nunca apagamos nada do PC, dos últimos 30 dias ou da Fototeca Compartilhada.",
        T::LibTabAbrirAsistente => "Liberar espaço…",
        T::LibTabVerificar => "Conferir cópias",
        T::FreeBtnResetVerify => "Conferir tudo do zero",
        T::SummaryLabel => "Resumo",
        T::SummaryDescription => "Como foi o último backup",
        T::SummaryEmpty => "O resumo aparece aqui depois do primeiro backup.",
        T::VerifyScope => "Quais cópias você quer conferir?",
        T::VerifyGlobal => "Todas as cópias",
        T::VerifySelected => "Só os meus períodos",
        T::VerifyCancel => "Cancelar",
        T::InventoryScope => "Quais meses você quer verificar?",
        T::RetryFilesAt => "Próxima tentativa dos arquivos:",
        T::AuditRepaired => "Reparados pela segunda cópia: {n}",
        T::AuditLost => "Não estão mais no iCloud nem na segunda cópia: {n}",
        T::AvSegundaFalta => "Não encontrei a segunda cópia: {d}",
        T::AvSegundaLista => "Segunda cópia em dia: {n} arquivos novos",
        T::AvReconstruido => "Registro reconstruído: {n} itens, {r} arquivos recuperados da segunda cópia, {m} ausentes",
        T::TitSegunda => "Salvando a segunda cópia",
        T::AhoraSegunda => "Copiando e conferindo no outro disco",
        T::EstSegunda => "Segunda cópia: {h} de {t}",
        T::TabFotos => "Fotos",
        T::FotosTit => "Suas fotos",
        T::FotosSub => "Tudo o que já está salvo neste PC",
        T::FotosTodas => "Todas",
        T::FotosFavoritas => "Favoritas",
        T::FotosBuscar => "Nome, álbum ou data (07/2024)",
        T::FotosBuscarCorto => "Buscar",
        T::FotosCargando => "Carregando suas fotos…",
        T::FotosNada => "Nenhuma foto encontrada",
        T::FotosNadaSub => "Tente outra data, nome ou álbum",
        T::FotosVacio => "Suas fotos vão aparecer aqui",
        T::FotosVacioSub => "Elas aparecem conforme são copiadas e conferidas",
        T::FotosRevision => "{n} itens que seriam apagados do iCloud",
        T::FotosVerTodas => "Ver todas",
        T::AsVerFotos => "Ver fotos",
        T::AsDosCopias => "Conferido nas duas cópias",
        T::AsUnaCopia => "A cópia deste PC será a única. É mais seguro ter uma segunda.",
        T::AsFaltaSegunda => "{n} ficam de fora: ainda não estão na segunda cópia",
        T::SegundaTit => "Segunda cópia",
        T::SegundaCarpeta => "Pasta em outro disco ou NAS",
        T::SegundaCarpetaSub => "Guarda tudo duas vezes, caso este disco falhe",
        T::SegundaExigir => "Liberar só o que estiver nas duas cópias",
        T::SegundaExigirSub => "Confere os dois arquivos antes de apagar do iCloud",
        T::SegundaElegir => "Escolher",
        T::SegundaQuitar => "Parar de usar",
        T::SegundaNo => "Uma só cópia",
        T::SegundaFuera => "Desconectada",
        T::SegundaLlena => "Sem espaço",
        T::SegundaParcial => "{n} de {t}",
        T::SegundaOk => "Em dia: {n} arquivos",
        T::SegundaMismoDisco => "No mesmo disco",
        T::SegundaCargando => "Conferindo…",
        T::DlgSegunda => "Escolha a pasta da segunda cópia",
        T::DlgSegundaDentro => "Escolha uma pasta fora do backup principal: dentro dele, ela não protege nada.",
        T::DlgSegundaMismo => "Essa pasta fica no mesmo disco do backup. Se o disco falhar, as duas se perdem. Usar mesmo assim?",
        T::HerrRecuperar => "Recuperar o backup",
        T::HerrRecuperarSub => "Reconstrói o registro, conserta arquivos e baixa só o que falta",
        T::DlgRecuperar => "O iCopy vai conferir todos os arquivos da pasta, consertar os danificados e baixar só o que faltar. Nada é apagado. Pode demorar. Começar?",
        T::FotosOcultas => "Ocultas",
        T::FotoOculta => "Oculta",
        T::AvMotorFallo => "O backup parou por um erro inesperado. O iCopy vai tentar de novo em {m} min.",
        T::AvMotorFalloManual => "O backup parou por um erro inesperado. Escolha Copiar agora para continuar.",
        T::AvConfigRestaurada => "Seus ajustes estavam danificados e foram recuperados da última cópia.",
        T::DlgConfigPerdida => "Os ajustes do iCopy estão danificados e não há uma cópia. Suas fotos não foram tocadas: escolha a mesma pasta e entre de novo.

O arquivo danificado foi guardado em:
{f}",
        T::DlgConfigIlegible => "O iCopy não consegue ler seus ajustes e vai fechar para não perdê-los.

{e}",
        T::OcultasTit => "Fotos ocultas",
        T::OcultasCopiar => "Fazer backup das fotos ocultas",
        T::OcultasCopiarSub => "Se não, só no iCloud. As já salvas continuam no PC.",
        T::OcultasLiberar => "Incluí-las ao liberar espaço",
        T::OcultasLiberarSub => "Se não, nunca são apagadas do iCloud.",
        T::AsOcultasQuedan => "Fotos ocultas que ficam no iCloud, como você escolheu: {n}",
        T::LogsSoloProblemas => "Só problemas",
        T::LogsSinProblemas => "Nenhum problema nos registros recentes.",
        T::ActividadCargando => "Carregando…",
        T::AccBorrarBusqueda => "Limpar a busca",
        T::AccMesAnterior => "Ir para o mês anterior",
        T::AccMesSiguiente => "Ir para o mês seguinte",
        T::AccVerMeses => "Ver os meses de {y}",
        T::AccOrden => "O que liberar primeiro",
        T::AccVideo => "vídeo",
        T::AccFavorita => "favorita",
        T::AccMantener => "Mantenha a barra de espaço pressionada por 2 segundos. Solte para cancelar.",
        T::AuditCounts => "Corretos: {ok} · Não encontrados: {missing} · Com outros problemas: {bad}",
        T::RoundStageSummary => "Inventariados: {listed}\nCópias válidas registradas no período: {valid}\nBaixados: {downloaded}\nValidados agora: {copied}\nFalhos: {failed} · Adiados: {deferred}\nPendentes: {pending}\nPróxima checagem: {next}",
        T::LibTabVerificarOtra => "Conferir outra pasta",
        T::LibTabBorrados => "Histórico de exclusões",
        T::LibTabHistorial => "Dá para desfazer por 30 dias",
        T::LibTabRestaurar => "Restaurar",
        T::LibTabRestaurarConf => "Confirmar?",
        T::LibTabCuenta => "Conta ativa: {c}",
        T::LibTabProtegidos => "{n} ficam ({b})",
        T::LibTabMetaRapida => "Meta rápida:",
        T::LibTabMetaMayor => "Maiores",
        T::LibTabMetaAntiguo => "Antigos",
        T::LibTabSinElegibles => "Nada ainda",
        T::LibTabVerProgreso => "Ver progresso",
        T::LibTabAbrirIcloud => "iCloud Fotos ↗",
        T::AsModoMeta => "Liberar uma quantidade",
        T::AsOrdenAntiguos => "Antigos",
        T::AsOrdenMayores => "Maiores",
        T::AsFiltroTodo => "Tudo",
        T::AsFiltroVideos => "Vídeos",
        T::AsFiltroFotos => "Fotos",
        T::AsMarcarTodos => "Todos",
        T::AsLimpiarSel => "Nenhum",
        T::AsManteniendo => "Liberando em {s} s…",
        T::AsSeg1 => "As cópias no seu PC nunca são apagadas",
        T::AsSeg2 => "No iCloud, ficam 30 dias em “Apagados” antes de sumir",
        T::AsSeg3 => "Os últimos 30 dias e a Fototeca Compartilhada não são tocados",
        T::AjustesTitulo => "Ajustes",
        T::AjustesSub => "Configure uma vez e esqueça.",
        T::AjustesAutoCheck => "Buscar fotos novas",
        T::AjustesAuto => "Automático",
        T::AjustesManual => "Quando eu pedir",
        T::AjustesIntervalo => "Frequência",
        T::AjustesAutoSave => "Salvar o que for novo",
        T::AjustesAutoSaveOn => "Automático",
        T::AjustesAutoSaveOff => "Quando eu pedir",
        T::AjustesConcurrencia => "Downloads ao mesmo tempo",
        T::AjustesAlcance => "O que salvar neste PC",
        T::AjustesTodo => "Toda a biblioteca",
        T::AjustesPeriodos => "Só alguns períodos",
        T::AjustesPeriodosPlaceholder => "Ex: 2026, 2025-11, 2025-12 ou 2024-01..2024-06",
        T::AjustesPeriodosOk => "{n} mês(es) escolhidos",
        T::AjustesRapidoEsteAnio => "+ Este ano",
        T::AjustesRapidoAnioAnt => "+ Ano ant.",
        T::AjustesRapido3Meses => "+ 3 meses",
        T::AjustesRapidoLimpiar => "Limpar",
        T::AjustesPeriodosSinCheck => "Busque no iCloud para escolher entre seus anos e meses.",
        T::AjustesBotComprobar => "Atualizar lista",
        T::AjustesPeriodosDisponibles => "Clique no ano para escolher, ou em › para ver os meses",
        T::AjustesPeriodosMesesDe => "Meses de {y}",
        T::AjustesFiltroMedia => "O que salvar",
        T::AjustesMediaTodos => "Fotos e vídeos",
        T::AjustesMediaFotos => "Só fotos",
        T::AjustesMediaVideos => "Só vídeos",
        T::AjustesMediaSinLive => "Sem vídeo Live Photo",
        T::AjustesReservaDisco => "Espaço livre mínimo",
        T::AjustesHorasSilencio => "Horário de descanso",
        T::AjustesVerifPeriodica => "Conferência automática",
        T::AjustesAlertaLiberar => "Aviso para liberar espaço",
        T::AjustesNotificaciones => "Notificações",
        T::AjustesNotifTodas => "Todas",
        T::AjustesNotifErrores => "Só problemas",
        T::AjustesNotifNo => "Desligadas",
        T::AjustesServidor => "Região do iCloud",
        T::AjustesIdioma => "Idioma",
        T::AjustesIdiomaAuto => "Automático",
        T::AjustesInicioWin => "Abrir com o Windows",
        T::AjustesActAuto => "Atualizações automáticas",
        T::AjustesSi => "Ativado",
        T::AjustesNo => "Desativado",
        T::BotGuardarAjustes => "Salvar alterações",
        T::BotAjustesGuardados => "Salvo!",
        T::BotRestablecer => "Voltar ao recomendado",
        T::LogsTitulo => "Logs de processos",
        T::LogsFuenteApp => "Aplicativo",
        T::LogsFuentePuente => "Conexão",
        T::LogsVacio => "Ainda não há atividade. Ela aparece aqui quando o backup começar.",
        T::LogsSinArchivo => "Ainda não há arquivo de registro",
        T::BotActualizar => "Atualizar",
        T::BotCopiarLogs => "Copiar",
        T::BotLogsCopiados => "Copiado!",
        T::BotExportarDiag => "Exportar",
        T::BotDiagExportado => "Exportado!",
        T::BotLimpiarLogs => "Limpar",
        T::AyudaDesc => "Todo o iCopy em quatro passos.",
        T::AyudaPaso1 => "Escolha onde salvar suas fotos e entre no iCloud. Tem mais de uma conta? Adicione todas aqui.",
        T::AyudaPaso2 => "Veja como está o backup e pause ou continue quando quiser. Pode fechar a janela: ele segue trabalhando.",
        T::AyudaPaso3 => "Decida o que salvar, com que frequência buscar fotos novas e quais avisos receber.",
        T::AyudaPaso4 => "Recupere espaço no iCloud com o que já está no seu PC. Você sempre revisa antes de apagar.",
        T::AyudaAdp => "Usa a Proteção Avançada de Dados? No iPhone, ative “Acessar Dados do iCloud na Web”.",
        T::AyudaTitulo => "Ajuda",
        T::AyudaComoTitulo => "Por onde começar",
        T::CopiaModoAuto => "A cada {h} h",
        T::CopiaModoManual => "Manual",
        T::CopiaModoSoloListar => "Só busca, não salva",
        T::CopiaAlcanceTodo => "Biblioteca completa",
        T::CopiaAlcancePeriodos => "Períodos: {p}",
        T::CopiaCarpeta => "Suas fotos estão em",
        T::CopiaAbrir => "Abrir ↗",
        T::CuentasSyncTodasDesc => "Uma após a outra, sem você precisar trocar de conta.",
        T::CuentasSecLista => "Suas contas",
        T::LibSecResumen => "Visão geral do seu espaço no iCloud",
        T::LibSecModos => "Quanto você quer liberar?",
        T::AjustesSecSync => "Backup automático",
        T::AjustesSecAlcance => "Qual parte da sua biblioteca",
        T::AjustesSecAlmacen => "Arquivos e espaço",
        T::AjustesSecApp => "Aplicativo",
        T::AjustesTodoSub => "Recomendado: nada fica de fora",
        T::AjustesPeriodosSub => "Escolha os anos ou meses",
        T::AjustesDescAutoCheck => "Em segundo plano, ou só quando você clicar no botão.",
        T::AjustesDescIntervalo => "De quanto em quanto tempo buscamos fotos novas no iCloud.",
        T::AjustesDescIntervaloOff => "Vale quando a busca é automática.",
        T::AjustesDescAutoSave => "Baixa assim que encontra, ou espera você pedir.",
        T::AjustesDescConcurrencia => "Mais downloads terminam antes, se sua internet permitir.",
        T::AjustesDescFiltroMedia => "Você pode deixar de fora os vídeos ou o clipe das Live Photos.",
        T::AjustesDescReservaDisco => "Pausamos o backup antes de encher seu disco.",
        T::AjustesDescHorasSilencio => "Sem backups automáticos nesse horário.",
        T::AjustesDescVerifPeriodica => "Conferimos se seus arquivos continuam intactos.",
        T::AjustesDescAlertaLiberar => "Avisamos quando valer a pena liberar espaço.",
        T::AjustesDescNotif => "Quais avisos do Windows você quer ver.",
        T::AjustesDescServidor => "Mude para icloud.com.cn só se sua conta for da China continental.",
        T::AjustesDescIdioma => "O idioma de todo o aplicativo.",
        T::AjustesDescInicioWin => "Começa a cuidar das suas fotos ao ligar o PC.",
        T::AjustesDescActAuto => "Instaladas sozinhas, sem interromper um backup.",
        T::AjustesSinGuardar => "Alterações não salvas",
        T::LogsSubApp => "Tudo o que o iCopy fez, passo a passo",
        T::LogsSubPuente => "A conversa entre o iCopy e o iCloud",
        T::LogsLineas => "{n} linhas",
        T::AyudaIr => "Abrir →",
        T::AsFiltroEtq => "Incluir:",
        T::AsVerBorrados => "Histórico de exclusões",
        T::LibPaso1 => "Escolha o que liberar",
        T::LibPaso2 => "Revise a lista",
        T::LibPaso3 => "Segure para confirmar",
        T::LibMetaTit => "Só um pouco",
        T::LibMetaSub => "Nós escolhemos os arquivos.",
        T::LibElegirPill => "Escolher ›",
        T::LibVerificadosPill => "{n} arquivos já seguros no seu PC",
        T::LibSecHistorial => "Liberado há pouco",
        T::AsModoDiasSub => "O que for mais antigo que o tempo escolhido sai do iCloud.",
        T::AsModoMetaSub => "Diga quantos GB você precisa e escolhemos os arquivos.",
        T::AsModoAniosSub => "Marque exatamente o que sai e o que fica.",
        T::AsHintBorrar => "O que você marcar sai do iCloud. Os últimos 30 dias ficam.",
        T::AsHintConservar => "O que você marcar fica no iCloud. O resto é liberado.",
        T::NavSecPrincipal => "MENU",
        T::NavSecSistema => "GERAL",
        T::DashTitulo => "Início",
        T::DashSub => "Suas fotos do iCloud, seguras no seu PC.",
        T::DashBiblioteca => "Sua biblioteca",
        T::DashProtegidos => "arquivos seguros",
        T::DashChartTit => "Sua biblioteca por ano",
        T::DashChartSalvos => "Neste PC",
        T::DashChartFaltan => "Só no iCloud",
        T::DashKpiProgreso => "Status do backup",
        T::DashKpiActividad => "Atividade",
        T::DashKpiLiberar => "Para liberar",
        T::DashKpiListado => "Última busca",
        T::DashKpiAbrir => "Ver opções ↗",
        T::LogNoGuardada => "Não foi possível salvar a configuração: {e}",
        T::MenuAbrirApp => "Abrir iCopy",
        T::MenuCopiar => "Copiar agora",
        T::MenuPausar => "Pausar",
        T::MenuReanudar => "Retomar",
        T::MenuVerificar => "Conferir todas as cópias",
        T::MenuVerificarCarpeta => "Conferir outra pasta…",
        T::DlgVerificarCarpeta => "iCopy: escolha a pasta com as cópias para verificar",
        T::MenuLiberar => "Liberar espaço no iCloud…",
        T::MenuAbrir => "Abrir pasta de fotos",
        T::MenuDestino => "Mudar destino…",
        T::MenuSesion => "Entrar no iCloud…",
        T::MenuAnadirCuenta => "Adicionar outra conta…",
        T::MenuCerrarSesion => "Sair do iCloud",
        T::MenuAuto => "Iniciar com o Windows",
        T::MenuBuscarAct => "Buscar atualizações",
        T::MenuActAuto => "Atualizar automaticamente",
        T::MenuSalir => "Sair",
        T::MenosDeUnMin => "menos de 1 min",
        T::DurMin => "~{m} min",
        T::DurH => "~{h} h",
        T::DurHMin => "~{h} h {m} min",
        T::DurDias => "~{d} dias",
        T::RestanteMenos => "menos de 1 min restante",
        T::Restantes => "{d} restantes",
        T::HaceMomento => "agora mesmo",
        T::HaceMin => "há {n} min",
        T::HaceH => "há {n} h",
        T::HaceDia => "há 1 dia",
        T::HaceDias => "há {n} dias",
        T::ParBytes => "{a} de {b} {u}",
        T::Ritmo => "~{n} itens/min",
        T::TitRenovando => "Reconectando ao iCloud…",
        T::TitRevisando => "Buscando fotos novas…",
        T::TitRenovandoN => "Reconectando ao iCloud… ({n} vistos)",
        T::TitRevisandoN => "Buscando fotos novas… ({n} vistos)",
        T::TitCopiando1 => "Salvando {n} item novo",
        T::TitCopiandoN => "Salvando {n} itens novos",
        T::TitVerificando => "Conferindo seu backup",
        T::TitAlDia => "Suas fotos estão seguras",
        T::TitVacio => "Tudo pronto para o primeiro backup",
        T::TitEspera => "Aguardando",
        T::TitPausa => "Backup em pausa",
        T::TitSesion => "Entre no iCloud para continuar",
        T::TitSinEspacio => "Seu disco está cheio",
        T::TitSinDestino => "Não encontramos sua pasta de fotos",
        T::TitElige => "Escolha onde salvar suas fotos",
        T::TitFallo => "Algo não saiu como esperado",
        T::UltimaRevision => "Verificado {hace}",
        T::ProximaMay => "Próxima em {d}",
        T::ProximaMin => "próxima em {d}",
        T::NuncaRevisado => "Ainda não verificamos seu iCloud",
        T::ListandoPrevisto => "{v} de ~{p}",
        T::ListandoMasQuePrevisto => "{v} listados (est. local: ~{p})",
        T::BuscandoNuevos => "Buscando fotos e vídeos novos",
        T::ArchivosDe => "{h} de {t} arquivos",
        T::RevisadosDe => "{h} de {t} arquivos conferidos",
        T::Fototeca => "Biblioteca: {v} de {t} arquivos · {b}",
        T::FototecaVacia => "Biblioteca: ainda vazia",
        T::AhoraRenovando => "Reconectando ao iCloud",
        T::AhoraConsultando => "Lendo sua biblioteca do iCloud",
        T::AhoraPreparando => "Preparando seus arquivos",
        T::AhoraComprobando => "Conferindo se cada arquivo está intacto",
        T::AhoraPrimera => "A primeira verificação começa em instantes",
        T::AhoraNada => "Nada pendente. Está tudo certo.",
        T::Pendiente1 => "Falta salvar {n} arquivo",
        T::PendientesN => "Faltam {n} arquivos para salvar",
        T::AhoraSesion => "O backup continua assim que você entrar",
        T::AhoraEspacio => "Libere espaço no disco para continuar",
        T::AhoraDisco => "Conecte o disco ou escolha outra pasta",
        T::AhoraMenu => "Escolha uma pasta em Contas",
        T::AhoraReintento => "Vamos tentar de novo automaticamente",
        T::EtqRitmo => "Ritmo",
        T::EtqVelocidad => "Velocidade",
        T::EtqMedia => "Velocidade",
        T::Midiendo => "medindo…",
        T::SinDescargasComprueba => "só conferindo",
        T::UltimaRonda => "{v} (último backup)",
        T::SinDescargas => "— (sem downloads recentes)",
        T::Nunca => "nunca",
        T::LibTitulo => "Liberando espaço no iCloud",
        T::LibTituloHecho => "Pronto! Espaço liberado no iCloud",
        T::LibTituloProblema => "A liberação ficou pela metade",
        T::LibTituloCancelado => "Liberação de espaço cancelada",
        T::LibConsultando => "Consultando o iCloud…",
        T::LibComprobando => "Conferindo as cópias no seu PC…",
        T::LibBorrando => "Apagando do iCloud…",
        T::LibPausa => "Pausado",
        T::LibEsperaApple => "A Apple pediu uma pausa · continuamos em {d}",
        T::LibEsperaAppleYa => "A Apple pediu uma pausa · continuando…",
        T::LibEsperando => "Aguardando sua confirmação…",
        T::LibTerminado => "Concluído {hace}",
        T::LibNoBorrados => " · {n} não puderam ser apagados",
        T::LibCancelada => "Cancelado {hace}",
        T::LibFalloMotivo => "Falhou {hace}: {e}",
        T::LibFallo => "Falhou {hace}",
        T::LibListandoDe => "{v} de ~{t} itens{eta}",
        T::LibListandoMasDe => "{v} itens listados (estimativa local: ~{t}){eta}",
        T::LibVistos => "{n} itens vistos",
        T::LibListos => "Prontos para apagar: {n} itens · {b}",
        T::LibLiberados1 => "{b} liberados ({n} item)",
        T::LibLiberadosN => "{b} liberados ({n} itens)",
        T::LibLiberadosParcial => "{b} liberados ({h} de {t} itens)",
        T::LibBorradosDe => "{h} de {t} apagados · {b}",
        T::LibFallidosReintento => "{n} não puderam ser apagados · haverá nova tentativa",
        T::LibVanAPapelera => "Vão para “Apagados” no iCloud · as cópias no PC ficam",
        T::LibConserva => "Mantém os últimos {d} dias e a Fototeca Compartilhada",
        T::LibConfirma => "Confirme para começar a apagar",
        T::LibVacia => "Esvazie “Apagados” no iPhone para ganhar o espaço agora",
        T::TipConfirmacion => "Liberando iCloud: aguardando sua confirmação",
        T::TipConsultando => "Liberando iCloud: consultando… ({n} vistos)",
        T::TipComprobando => "Liberando iCloud: conferindo {h} de {t}",
        T::TipBorrando => "Liberando iCloud: {h} de {t} apagados ({p} %){eta}",
        T::TipEsperaApple => "Liberando iCloud: a Apple pediu para esperar ({h} de {t})",
        T::TipEnPausa => "Liberando iCloud: pausado ({h} de {t})",
        T::EstAlDia => "Em dia — {p}",
        T::EstEspera => "Aguardando — {p}",
        T::EstCopiando => "Copiando {h} de {t}…{pct}",
        T::EstDelTotal => " · {p} % do total",
        T::EstVerificando => "Verificando {h} de {t}…",
        T::EstPausa => "Pausado — {p}",
        T::EstSesion => "Entre no iCloud (menu → Entrar)",
        T::EstSinEspacio => "Sem espaço no disco de destino",
        T::EstSinDestino => "Pasta de destino não encontrada (disco desconectado?)",
        T::EstElige => "Escolha uma pasta de destino (menu → Mudar destino)",
        T::EstError => "Erro: {m}",
        T::EstNada => "nada copiado ainda",
        T::EstArchivos => "{v} de {t} arquivos ({p}%)",
        T::MenuIniciando => "iCopy — iniciando…",
        T::SummaryErrors => "Últimos problemas (até 20):",
        T::AvEspacioLiberable => "Você pode liberar {b} no iCloud: já está seguro no seu PC.",
        T::MenuAutoMac => "Abrir ao iniciar sessão",
        T::MenuActualizarA => "Reiniciar e atualizar para {v}",
        T::DlgDestino => "iCopy: escolha onde salvar as fotos",
        T::DlgNuevoDestino => "iCopy: nova pasta de destino",
        T::AvCopiados => "{n} arquivos novos salvos no seu PC",
        T::AvSesion => "Sua sessão do iCloud expirou. Menu do ícone → Entrar no iCloud…",
        T::AvSinEspacio => "Sem espaço em {d}",
        T::AvCopiaEnMarcha => "Há um backup em andamento. Tente quando terminar.",
        T::AvVerificado => "Tudo certo: {n} arquivos intactos",
        T::AvDanados => "{n} arquivos danificados ou ausentes; serão baixados de novo",
        T::AvNoVerificado => "Não foi possível verificar: {e}",
        T::AvRenovando => "Renovando links ({n})…",
        T::AvLiberado => "Espaço liberado: {b} ({n} itens). Esvazie “Apagados” no iPhone para recuperá-lo.",
        T::AvLiberarFallo => "Não foi possível liberar espaço: {e}",
        T::AvActTitulo => "Atualização do iCopy",
        T::AvActLista => "O iCopy {v} está pronto. Será instalado quando nada estiver sendo copiado.",
        T::AvActListaManual => "O iCopy {v} está pronto. Menu do ícone → Reiniciar e atualizar.",
        T::AvActAlDia => "Você tem a versão mais recente ({v}).",
        T::AvActError => "Não foi possível buscar atualizações: {e}",
        T::AvActFalloInstalar => "Não foi possível instalar o iCopy {v}. A cópia continua com a versão atual.",
        T::AvActLiberando => "A atualização será feita quando a liberação de espaço terminar.",
        T::AvRestaurados => "{n} itens restaurados no iCloud",
        T::LogVentana => "Entrar · iCopy",
        T::LogTitulo => "Entrar no iCloud",
        T::LogSubCred => "Use seu ID Apple. A senha é enviada apenas à Apple; o iCopy não a guarda.",
        T::LogSubCodigo => "Digite o código de 6 dígitos que apareceu no seu iPhone.",
        T::LogComprobando => "Conferindo sua sessão…",
        T::LogComprobandoSub => "Conferindo se a sessão de {id} ainda está ativa…",
        T::LogYa => "Você já entrou",
        T::LogYaSub => "Conectado como {id}. O iCopy avisará quando a sessão expirar.",
        T::LogAppleId => "ID Apple",
        T::LogContrasena => "Senha",
        T::LogCodigo => "Código de verificação",
        T::LogCancelar => "Cancelar",
        T::LogEntrar => "Entrar",
        T::LogVerificar => "Verificar",
        T::LogCambiar => "Usar outra conta",
        T::LogCerrar => "Fechar",
        T::LogFaltaId => "Digite seu ID Apple.",
        T::LogFaltaPw => "Digite a senha.",
        T::LogConectando => "Conectando à Apple…",
        T::LogSeisDigitos => "O código tem 6 dígitos.",
        T::LogVerificando => "Verificando o código…",
        T::LogCaducada => "Sua sessão expirou. Digite a senha novamente.",
        T::LogNoComprobada => "Não foi possível conferir a sessão: {m}",
        T::LogHecho => "Pronto, você entrou. A sessão dura cerca de 2 meses; o iCopy avisará quando expirar.",
        T::LogCodigoEnviado => "A Apple enviou um código ao seu iPhone.",
        T::LogEmpezar => "Comece de novo.",
        T::LogIncorrectos => "ID Apple ou senha incorretos",
        T::LogSinConexion => "Não foi possível conectar à Apple: {e}",
        T::LogDemasiados => "Muitos códigos errados. Comece de novo.",
        T::LogCodigoMal => "Código errado, tente de novo.",
        T::LogNoVerificado => "Não foi possível verificar o código: {e}",
        T::LogNoValida => "A sessão não é válida: {e}",
        T::AsVentana => "Liberar espaço no iCloud",
        T::AsPaso1 => "Escolher",
        T::AsPaso2 => "Revisar",
        T::AsPaso3 => "Confirmar",
        T::AsPaso4 => "Em andamento",
        T::AsPaso5 => "Resultado",
        T::AsElegirSub => "Escolha o que apagar do iCloud. Só entra o que já está seguro no seu PC.",
        T::AsModoDias => "Manter o mais recente",
        T::AsModoAnios => "Escolher anos e meses",
        T::AsAccionBorrar => "Apagar",
        T::AsAccionConservar => "Manter",
        T::AsTodosAnios => "← Anos",
        T::AsTodoElAnio => "Ano inteiro",
        T::AsLimpiarAnio => "Limpar ano",
        T::AsParcial => "{n} m",
        T::AsUltimos => "Manter os últimos:",
        T::Preset30 => "30 dias",
        T::Preset90 => "3 meses",
        T::Preset180 => "6 meses",
        T::Preset365 => "1 ano",
        T::Preset730 => "2 anos",
        T::Preset1095 => "3 anos",
        T::AsAnioCifras => "{n} · {b}",
        T::AsSinInventario => "Você poderá escolher quando o primeiro backup terminar.",
        T::AsSeLiberaran => "~{n} itens serão liberados · {b}",
        T::AsNadaSeleccionado => "Com esta seleção não há nada para liberar",
        T::AsRango => "De {desde} a {hasta}",
        T::AsNoSeTocan => "Ficam no iCloud:",
        T::AsTodoCopiado => "Tudo o que você escolheu já está seguro no seu PC",
        T::AsExclNoCopiados => "{n} ainda não copiados",
        T::AsExclCompartida => "{n} na Fototeca Compartilhada",
        T::AsExclNoLiberables => "{n} que o iCopy ainda não copia",
        T::AsExclRecientes => "{n} adicionados há menos de 30 dias",
        T::AsAtipicos => "{n} com formato incomum, já conferidos",
        T::AsCancelar => "Cancelar",
        T::AsRevisarBtn => "Revisar",
        T::AsAtras => "Voltar",
        T::AsContinuar => "Continuar",
        T::AsRevisandoTit => "Conferindo antes de apagar",
        T::AsRevisandoSub => "Lemos o iCloud de novo e conferimos cada arquivo no seu PC. Nada é apagado ainda.",
        T::AsListoTit => "Pronto para liberar",
        T::AsListoLinea => "{n} itens · {b}",
        T::AsReverificados => "Os {n} arquivos no seu PC estão completos e intactos",
        T::AsExcluidosReverif => "{n} ficam no iCloud: a cópia falhou e será baixada de novo",
        T::AsNadaQueLiberar => "Não há nada para liberar com esta opção",
        T::AsVerLista => "Ver lista",
        T::AsAbrirCarpetas => "Abrir pasta",
        T::AsRevisionFallo => "Não foi possível revisar: {e}",
        T::AsConfirmarTit => "Confirme para liberar {b}",
        T::AsConfirmarTexto => "{n} itens vão para “Apagados” no iCloud, também no seu iPhone e nos outros dispositivos. As cópias no seu PC não são tocadas.",
        T::AsEntiendo => "Entendo que saem do iCloud e que tenho 30 dias para recuperá-los",
        T::AsMantener => "Liberar {b}",
        T::AsMantenerAyuda => "Segure por 2 segundos (ou a barra de espaço)",
        T::AsMantenerMarca => "Marque a caixa para continuar",
        T::AsEnMarchaTit => "Liberando espaço no iCloud",
        T::AsEnMarchaSub => "Pode fechar esta janela. Continuamos em segundo plano.",
        T::AsPausar => "Pausar",
        T::AsReanudar => "Retomar",
        T::AsCancelarBorrado => "Cancelar",
        T::AsCancelando => "Cancelando após o lote atual…",
        T::AsResultadoTit => "{b} liberados",
        T::AsResultadoCancelado => "Cancelado: {b} liberados",
        T::AsResultadoElementos => "{n} itens movidos para “Apagados”",
        T::AsResultadoFallidos => "{n} não puderam ser apagados; haverá nova tentativa na próxima vez",
        T::AsResultadoVaciar => "Para recuperar o espaço agora: no iPhone, Fotos → Álbuns → Apagados → Apagar Tudo.",
        T::AsResultadoNada => "Nada foi apagado",
        T::AsRestaurar => "Restaurar esta exclusão",
        T::AsRestaurarSeguro => "Clique de novo para restaurar",
        T::AsRestaurando => "Restaurando…",
        T::AsRestaurados => "{n} itens restaurados",
        T::AsRestauradosFallos => "{n} restaurados; {f} não puderam ser restaurados",
        T::AsRestaurarFallo => "Não foi possível restaurar: {e}",
        T::AsCerrar => "Fechar",
        T::AsOcupado => "A exclusão anterior ainda não terminou",
        T::LibSecHerramientas => "Mais opções",
        T::LibHerrCarpetaSub => "Moveu fotos para outro disco? Confira se estão bem.",
        T::LibHerrResetSub => "Lê todos os seus arquivos de novo. Não apaga nada.",
        T::LibHerrBorradosSub => "A lista completa do que você apagou do iCloud com o iCopy.",
        T::LibItems => "{n} itens",
    }
}

/// String in the current language.
pub fn t(c: T) -> &'static str {
    c.en(idioma())
}

/// String with `{name}` placeholders filled in.
pub fn tf(c: T, args: &[(&str, &dyn Display)]) -> String {
    let mut s = t(c).to_string();
    for (k, v) in args {
        s = s.replace(&format!("{{{k}}}"), &v.to_string());
    }
    s
}

/// 12430 -> "12.430" (Spanish/Portuguese) or "12,430" (English).
pub fn miles(n: u64) -> String {
    let sep = if idioma() == Idioma::En { ',' } else { '.' };
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(sep);
        }
        out.push(c);
    }
    out
}

/// Number with one decimal place: "16,1" (Spanish/Portuguese) or "16.1" (English).
pub fn decimal1(x: f64) -> String {
    let s = format!("{x:.1}");
    if idioma() == Idioma::En {
        s
    } else {
        s.replace('.', ",")
    }
}

/// Abbreviated month and year of a unix timestamp (local time): "mar 2019" / "Mar 2019".
pub fn mes_anio(unix: i64) -> String {
    use chrono::Datelike;
    const ES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"];
    const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const PT: [&str; 12] = ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"];
    let f = chrono::DateTime::from_timestamp(unix, 0).unwrap_or_default().with_timezone(&chrono::Local);
    let m = f.month0() as usize;
    let name = match idioma() {
        Idioma::Es => ES[m],
        Idioma::En => EN[m],
        Idioma::Pt => PT[m],
    };
    format!("{name} {}", f.year())
}

/// Full month name (1..=12) in the current language.
pub fn mes_nombre(m: u32) -> &'static str {
    const ES: [&str; 12] = ["Enero", "Febrero", "Marzo", "Abril", "Mayo", "Junio", "Julio", "Agosto", "Septiembre", "Octubre", "Noviembre", "Diciembre"];
    const EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const PT: [&str; 12] = ["Janeiro", "Fevereiro", "Março", "Abril", "Maio", "Junho", "Julho", "Agosto", "Setembro", "Outubro", "Novembro", "Dezembro"];
    let names = match idioma() {
        Idioma::Es => ES,
        Idioma::En => EN,
        Idioma::Pt => PT,
    };
    names[(m.clamp(1, 12) - 1) as usize]
}

/// Title of a month given as `2024-07`: "Julio de 2024" / "July 2024".
pub fn mes_largo(key: &str) -> String {
    match key.split_once('-').and_then(|(y, m)| Some((y, m.parse().ok()?))) {
        Some((y, m)) if idioma() == Idioma::En => format!("{} {y}", mes_nombre(m)),
        Some((y, m)) => format!("{} de {y}", mes_nombre(m)),
        None => key.to_string(),
    }
}

textos! {
    // Panel: header and buttons
    IndVivo => "Copiando", "Copying";
    IndAlDia => "Al día", "Up to date";
    IndEspera => "En espera", "Waiting";
    IndPausa => "En pausa", "Paused";
    IndSesion => "Inicia sesión", "Sign in";
    IndAtencion => "Requiere tu atención", "Needs attention";
    IndError => "Error", "Error";
    BotPausar => "Pausar copia", "Pause backup";
    BotReanudar => "Continuar copia", "Resume backup";
    BotRevisar => "Buscar fotos nuevas", "Check for new photos";
    BotSesion => "Iniciar sesión", "Sign in to iCloud";
    BotCarpeta => "Ver mis fotos", "View my photos";
    BotLiberar => "Liberar espacio", "Free up space";
    FilaAhora => "Ahora", "Now";
    FilaListado => "Último listado de iCloud", "Last iCloud scan";
    FilaErrores => "Con problemas", "Issues";
    // Durations
    MenosDeUnMin => "menos de 1 min", "less than 1 min";
    DurMin => "~{m} min", "~{m} min";
    DurH => "~{h} h", "~{h} h";
    DurHMin => "~{h} h {m} min", "~{h} h {m} min";
    DurDias => "~{d} días", "~{d} days";
    RestanteMenos => "menos de 1 min restante", "less than 1 min left";
    Restantes => "{d} restantes", "{d} left";
    HaceMomento => "hace un momento", "just now";
    HaceMin => "hace {n} min", "{n} min ago";
    HaceH => "hace {n} h", "{n} h ago";
    HaceDia => "hace 1 día", "1 day ago";
    HaceDias => "hace {n} días", "{n} days ago";
    ParBytes => "{a} de {b} {u}", "{a} of {b} {u}";
    Ritmo => "~{n} elementos/min", "~{n} items/min";
    // Panel: titles
    TitRenovando => "Reconectando con iCloud…", "Reconnecting to iCloud…";
    TitRevisando => "Buscando fotos nuevas…", "Looking for new photos…";
    TitRenovandoN => "Reconectando con iCloud… ({n} vistos)", "Reconnecting to iCloud… ({n} seen)";
    TitRevisandoN => "Buscando fotos nuevas… ({n} vistos)", "Looking for new photos… ({n} seen)";
    TitCopiando1 => "Guardando {n} archivo nuevo", "Saving {n} new item";
    TitCopiandoN => "Guardando {n} archivos nuevos", "Saving {n} new items";
    TitVerificando => "Comprobando tu copia", "Checking your backup";
    TitAlDia => "Tus fotos están a salvo", "Your photos are safe";
    TitVacio => "Todo listo para tu primera copia", "Ready for your first backup";
    TitEspera => "En espera", "Waiting";
    TitPausa => "Copia en pausa", "Backup paused";
    TitSesion => "Inicia sesión para continuar", "Sign in to continue";
    TitSinEspacio => "El disco está lleno", "Your disk is full";
    TitSinDestino => "No encontramos tu carpeta de fotos", "We can't find your photos folder";
    TitElige => "Elige dónde guardar tus fotos", "Choose where to save your photos";
    TitFallo => "Algo no salió bien", "Something went wrong";
    UltimaRevision => "Revisado {hace}", "Checked {hace}";
    ProximaMay => "Próxima en {d}", "Next in {d}";
    ProximaMin => "próxima en {d}", "next in {d}";
    NuncaRevisado => "Todavía no hemos revisado tu iCloud", "We haven't checked your iCloud yet";
    ListandoPrevisto => "{v} de ~{p}", "{v} of ~{p}";
    ListandoMasQuePrevisto => "{v} listados (est. local: ~{p})", "{v} listed (local est.: ~{p})";
    BuscandoNuevos => "Buscando fotos y vídeos nuevos", "Looking for new photos and videos";
    ArchivosDe => "{h} de {t} archivos", "{h} of {t} files";
    RevisadosDe => "{h} de {t} archivos revisados", "{h} of {t} files checked";
    Fototeca => "Fototeca: {v} de {t} archivos · {b}", "Library: {v} of {t} files · {b}";
    FototecaVacia => "Fototeca: aún vacía", "Library: still empty";
    AhoraRenovando => "Reconectando con iCloud", "Reconnecting to iCloud";
    AhoraConsultando => "Leyendo tu fototeca de iCloud", "Reading your iCloud library";
    AhoraPreparando => "Preparando tus archivos", "Getting your files ready";
    AhoraComprobando => "Comprobando que cada archivo esté intacto", "Making sure every file is intact";
    AhoraPrimera => "La primera revisión empezará enseguida", "The first check will start shortly";
    AhoraNada => "Nada pendiente. Todo en orden.", "Nothing pending. You're all set.";
    Pendiente1 => "Falta {n} archivo por guardar", "{n} file left to save";
    PendientesN => "Faltan {n} archivos por guardar", "{n} files left to save";
    AhoraSesion => "La copia continúa en cuanto entres", "Your backup continues once you sign in";
    AhoraEspacio => "Libera espacio en el disco para continuar", "Free up space on the disk to continue";
    AhoraDisco => "Conecta el disco o elige otra carpeta", "Connect the disk or choose another folder";
    AhoraMenu => "Elige una carpeta en Cuentas", "Choose a folder in Accounts";
    AhoraReintento => "Lo intentaremos de nuevo automáticamente", "We'll try again automatically";
    EtqRitmo => "Ritmo", "Pace";
    EtqVelocidad => "Velocidad", "Speed";
    EtqMedia => "Velocidad", "Speed";
    Midiendo => "midiendo…", "measuring…";
    SinDescargasComprueba => "solo comprobando", "checking only";
    UltimaRonda => "{v} (última copia)", "{v} (last backup)";
    SinDescargas => "— (sin descargas recientes)", "— (no recent downloads)";
    Nunca => "nunca", "never";
    // Panel: free up space
    LibTitulo => "Liberando espacio en iCloud", "Freeing up iCloud space";
    LibTituloHecho => "¡Listo! Espacio liberado en iCloud", "Done! iCloud space freed up";
    LibTituloProblema => "La liberación quedó a medias", "Freeing up space didn't finish";
    LibTituloCancelado => "Liberación cancelada", "Freeing up space cancelled";
    LibConsultando => "Consultando iCloud…", "Checking iCloud…";
    LibComprobando => "Comprobando tus copias en el PC…", "Checking the copies on your PC…";
    LibBorrando => "Borrando de iCloud…", "Deleting from iCloud…";
    LibPausa => "En pausa", "Paused";
    LibEsperaApple => "Apple pidió una pausa · seguimos en {d}", "Apple asked for a pause · resuming in {d}";
    LibEsperaAppleYa => "Apple pidió una pausa · continuando…", "Apple asked for a pause · resuming…";
    LibEsperando => "Esperando tu confirmación…", "Waiting for your confirmation…";
    LibTerminado => "Terminado {hace}", "Finished {hace}";
    LibNoBorrados => " · {n} no se pudieron borrar", " · {n} couldn't be deleted";
    LibCancelada => "Cancelada {hace}", "Cancelled {hace}";
    LibFalloMotivo => "Falló {hace}: {e}", "Failed {hace}: {e}";
    LibFallo => "Falló {hace}", "Failed {hace}";
    LibDetenido => "Última actualización {hace}; estado sin confirmar", "Last update {hace}; status unconfirmed";
    LibListandoDe => "{v} de ~{t} elementos{eta}", "{v} of ~{t} items{eta}";
    LibListandoMasDe => "{v} elementos listados (estimación local: ~{t}){eta}", "{v} items listed (local estimate: ~{t}){eta}";
    LibVistos => "{n} elementos vistos", "{n} items seen";
    LibListos => "Listos para borrar: {n} elementos · {b}", "Ready to delete: {n} items · {b}";
    LibLiberados1 => "Liberados {b} ({n} elemento)", "Freed up {b} ({n} item)";
    LibLiberadosN => "Liberados {b} ({n} elementos)", "Freed up {b} ({n} items)";
    LibLiberadosParcial => "Liberados {b} ({h} de {t} elementos)", "Freed up {b} ({h} of {t} items)";
    LibBorradosDe => "Borrados {h} de {t} · {b}", "Deleted {h} of {t} · {b}";
    LibNadaBorrado => "Sin eliminaciones confirmadas", "No deletions confirmed";
    LibFallidosReintento => "{n} no se pudieron borrar · se reintentarán", "{n} couldn't be deleted · they'll be retried";
    LibVanAPapelera => "Van a «Eliminado recientemente» en iCloud · tus copias del PC no se tocan", "They go to “Recently Deleted” · the copies on your PC stay";
    LibConserva => "Se conservan los últimos {d} días y la Fototeca Compartida", "Keeps the last {d} days and the Shared Library";
    LibConfirma => "Confirma para empezar a borrar", "Confirm to start deleting";
    LibVacia => "Vacía «Eliminado recientemente» en el iPhone para recuperar el espacio ya", "Empty “Recently Deleted” on your iPhone to get the space now";
    LibReintentar => "Revisa Eliminados recientemente en iCloud antes de reintentar", "Check Recently Deleted in iCloud before retrying";
    TipConfirmacion => "Liberando iCloud: esperando tu confirmación", "Freeing iCloud: waiting for your confirmation";
    TipConsultando => "Liberando iCloud: consultando… ({n} vistos)", "Freeing iCloud: checking… ({n} seen)";
    TipComprobando => "Liberando iCloud: comprobando {h} de {t}", "Freeing iCloud: checking {h} of {t}";
    TipBorrando => "Liberando iCloud: {h} de {t} borrados ({p} %){eta}", "Freeing iCloud: {h} of {t} deleted ({p} %){eta}";
    TipEsperaApple => "Liberando iCloud: Apple pidió esperar ({h} de {t})", "Freeing iCloud: Apple asked to wait ({h} of {t})";
    TipEnPausa => "Liberando iCloud: en pausa ({h} de {t})", "Freeing iCloud: paused ({h} of {t})";
    // Status (menu and tooltip)
    EstAlDia => "Al día — {p}", "Up to date — {p}";
    EstEspera => "En espera — {p}", "Waiting — {p}";
    EstCopiando => "Copiando {h} de {t}…{pct}", "Copying {h} of {t}…{pct}";
    EstDelTotal => " · {p} % del total", " · {p} % of total";
    EstVerificando => "Verificando {h} de {t}…", "Verifying {h} of {t}…";
    EstPausa => "En pausa — {p}", "Paused — {p}";
    EstSesion => "Inicia sesión en iCloud (menú → Iniciar sesión)", "Sign in to iCloud (menu → Sign in)";
    EstSinEspacio => "Sin espacio en el disco destino", "No space on the destination disk";
    EstSinDestino => "No encuentro la carpeta destino (¿disco desconectado?)", "Can't find the destination folder (disk disconnected?)";
    EstElige => "Elige una carpeta destino (menú → Cambiar destino)", "Choose a destination folder (menu → Change destination)";
    EstError => "Error: {m}", "Error: {m}";
    EstNada => "nada copiado aún", "nothing copied yet";
    EstArchivos => "{v} de {t} archivos ({p}%)", "{v} of {t} files ({p}%)";
    // Tray icon menu
    MenuAbrirApp => "Abrir iCopy", "Open iCopy";
    MenuIniciando => "icopia — iniciando…", "icopia — starting…";
    MenuCopiar => "Copiar ahora", "Copy now";
    MenuPausar => "Pausar", "Pause";
    MenuReanudar => "Reanudar", "Resume";
    MenuVerificar => "Comprobar todas las copias", "Check all copies";
    MenuVerificarCarpeta => "Comprobar otra carpeta…", "Check another folder…";
    DlgVerificarCarpeta => "iCopy: elige la carpeta con las copias a verificar", "iCopy: choose the folder with copies to verify";
    MenuLiberar => "Liberar espacio en iCloud…", "Free up iCloud space…";
    MenuAbrir => "Abrir carpeta de fotos", "Open photos folder";
    MenuDestino => "Cambiar destino…", "Change destination…";
    MenuSesion => "Iniciar sesión en iCloud…", "Sign in to iCloud…";
    MenuAnadirCuenta => "Añadir otra cuenta de iCloud…", "Add another iCloud account…";
    MenuCerrarSesion => "Cerrar sesión de iCloud", "Sign out of iCloud";
    // Main window tabs, Accounts, Free up, Settings, Logs, and Help
    TabCopia => "Inicio", "Home";
    TabCuentas => "Cuentas", "Accounts";
    TabLiberar => "Liberar espacio", "Free up space";
    TabAjustes => "Ajustes", "Settings";
    MetricsLabel => "Fototeca", "Library";
    MetricsEmpty => "Busca fotos nuevas para ver aquí tu fototeca mes a mes.", "Check for new photos to see your library month by month.";
    MetricsDescription => "Tu fototeca, mes a mes", "Your library, month by month";
    MetricsInventory => "iCloud: {n} elementos · Actualizado el {date}", "iCloud: {n} items · Updated {date}";
    MetricsLocal => "En este PC: {saved}   ·   Borrados de iCloud con iCopy: {deleted}", "On this PC: {saved}   ·   Deleted from iCloud with iCopy: {deleted}";
    MetricsScope => "Períodos seleccionados", "Selected periods";
    MetricsCounts => "{total} elementos   ·   {saved} guardados   ·   {pending} pendientes", "{total} items   ·   {saved} saved   ·   {pending} pending";
    MetricsMonths => "Por mes (* seleccionado)", "By month (* selected)";
    TabLogs => "Actividad", "Activity";
    TabAyuda => "Ayuda", "Help";
    LibTabTitulo => "Liberar espacio", "Free up space";
    LibTabSub => "De iCloud solo sale lo que ya está en tu PC.", "Only what's on your PC leaves iCloud.";
    LibTabListo => "Puedes liberar ahora", "You can free up now";
    LibTabListoCifras => "{n} elementos verificados · {b}", "{n} verified items · {b}";
    LibTabNada => "Aún no hay nada que liberar. Aparecerá aquí lo que lleve más de 30 días guardado en tu PC.", "Nothing to free up yet. Items saved on your PC and older than 30 days will show up here.";
    LibTabOptDescargado => "Todo lo que ya está en el PC", "Everything already on your PC";
    LibTabOptDescargadoSub => "Libera el máximo. Conserva los últimos 30 días.", "Frees the most space. Keeps the last 30 days.";
    LibTabOptVideos => "Solo los vídeos", "Videos only";
    LibTabOptVideosSub => "Mucho espacio con pocos archivos. Tus fotos siguen en iCloud.", "Lots of space from few files. Your photos stay in iCloud.";
    LibTabDesglose => "{p} fotos ({pb}) · {v} vídeos ({vb})", "{p} photos ({pb}) · {v} videos ({vb})";
    LibTabDiasRestantes => "quedan {d} días", "{d} days left";
    LibTabVerifInline => "Comprobando tus copias: {p}% ({d} de {t})", "Checking your copies: {p}% ({d} of {t})";
    AsLote => "Lote", "Batch";
    AsLoteVal => "{cur} de {tot}", "{cur} of {tot}";
    AsVelocidad => "Velocidad", "Speed";
    AsRestante => "Tiempo restante", "Time left";
    AsLiberadoHastaAhora => "Liberado hasta ahora", "Freed so far";
    AsApplePausaBanner => "Apple pidió una pausa breve. Seguimos solos en {d}; no tienes que hacer nada.", "Apple asked for a short pause. We'll resume on our own in {d}; nothing for you to do.";
    AsSegundoPlano => "Ocultar ventana", "Hide window";
    AsAbrirIcloud => "Abrir iCloud Fotos", "Open iCloud Photos";
    AsTopPeriodos => "Mayores periodos: {s}", "Largest periods: {s}";
    LibTabOptPeriodos => "Solo los periodos que copias", "Only the periods you back up";
    LibTabOptPeriodosSub => "Los que elegiste en Ajustes: {p}", "The ones you chose in Settings: {p}";
    LibTabOpt6Meses => "Conservar los últimos 6 meses", "Keep the last 6 months";
    LibTabOpt6MesesSub => "Lo reciente sigue en el iPhone; lo anterior queda en tu PC.", "Recent items stay on your iPhone; older ones stay on your PC.";
    LibTabOpt1Anio => "Conservar el último año", "Keep the last year";
    LibTabOpt1AnioSub => "Doce meses a mano en iCloud; lo anterior queda en tu PC.", "Twelve months at hand in iCloud; older items stay on your PC.";
    LibTabOptPersonal => "Elegir años y meses", "Choose years and months";
    LibTabOptPersonalSub => "Decide tú qué se borra y qué se queda.", "You decide what goes and what stays.";
    LibTabSeguridad => "Comprobamos cada copia en tu PC antes de borrar. Nunca borramos nada del PC, ni los últimos 30 días, ni la Fototeca Compartida.", "We check every copy on your PC before deleting. We never delete from your PC, the last 30 days, or the Shared Library.";
    LibTabAbrirAsistente => "Liberar espacio…", "Free up space…";
    LibTabVerificar => "Comprobar copias", "Check copies";
    FreeBtnResetVerify => "Comprobar todo desde cero", "Check everything from scratch";
    VerifyScope => "¿Qué copias quieres comprobar?", "Which copies do you want to check?";
    VerifyGlobal => "Todas las copias", "All copies";
    VerifySelected => "Solo mis periodos", "Only my periods";
    RetryFilesAt => "Reintento de archivos:", "File retry:";
    InventoryScope => "¿Qué meses quieres revisar?", "Which months do you want to check?";
    AuditRepaired => "Reparados desde la segunda copia: {n}", "Repaired from the second copy: {n}";
    AuditLost => "Ya no están en iCloud ni en la segunda copia: {n}", "No longer in iCloud or in the second copy: {n}";
    AvSegundaFalta => "No encuentro la segunda copia: {d}", "Second copy not found: {d}";
    AvSegundaLista => "Segunda copia al día: {n} archivos nuevos", "Second copy up to date: {n} new files";
    AvReconstruido => "Registro reconstruido: {n} elementos, {r} archivos recuperados de la segunda copia, {m} ausentes", "Registry rebuilt: {n} items, {r} files recovered from the second copy, {m} missing";
    TitSegunda => "Guardando la segunda copia", "Saving the second copy";
    AhoraSegunda => "Copiando y comprobando en el otro disco", "Copying and checking on the other disk";
    EstSegunda => "Segunda copia: {h} de {t}", "Second copy: {h} of {t}";
    TabFotos => "Fotos", "Photos";
    FotosTit => "Tus fotos", "Your photos";
    FotosSub => "Todo lo que ya está guardado en este PC", "Everything already saved on this PC";
    FotosTodas => "Todas", "All";
    FotosFavoritas => "Favoritas", "Favorites";
    FotosBuscar => "Nombre, álbum o fecha (07/2024)", "Name, album, or date (07/2024)";
    FotosBuscarCorto => "Buscar", "Search";
    FotosCargando => "Cargando tus fotos…", "Loading your photos…";
    FotosNada => "No hay fotos con ese filtro", "No photos match";
    FotosNadaSub => "Prueba con otra fecha, nombre o álbum", "Try another date, name, or album";
    FotosVacio => "Aquí verás tus fotos", "Your photos will show up here";
    FotosVacioSub => "Aparecen a medida que se copian y comprueban", "They appear as they are copied and checked";
    FotosRevision => "{n} elementos que se borrarían de iCloud", "{n} items that would be removed from iCloud";
    FotosVerTodas => "Ver todas", "Show all";
    AsVerFotos => "Ver fotos", "View photos";
    AsDosCopias => "Comprobado en las dos copias", "Checked in both copies";
    AsUnaCopia => "La copia de este PC será la única. Conviene tener una segunda.", "The copy on this PC will be the only one. A second copy is safer.";
    AsFaltaSegunda => "{n} quedan fuera: aún no están en la segunda copia", "{n} left out: not in the second copy yet";
    SegundaTit => "Segunda copia", "Second copy";
    SegundaCarpeta => "Carpeta en otro disco o NAS", "Folder on another disk or NAS";
    SegundaCarpetaSub => "Guarda todo dos veces, por si falla este disco", "Keeps everything twice, in case this disk fails";
    SegundaExigir => "Liberar solo lo que esté en las dos copias", "Only free up what is in both copies";
    SegundaExigirSub => "Antes de borrar de iCloud, comprueba los dos archivos", "Checks both files before removing anything from iCloud";
    SegundaElegir => "Elegir", "Choose";
    SegundaQuitar => "Dejar de usar", "Stop using";
    SegundaNo => "Una sola copia", "Single copy";
    SegundaFuera => "Desconectada", "Disconnected";
    SegundaLlena => "Sin espacio", "Disk full";
    SegundaParcial => "{n} de {t}", "{n} of {t}";
    SegundaOk => "Al día: {n} archivos", "Up to date: {n} files";
    SegundaMismoDisco => "En el mismo disco", "On the same disk";
    SegundaCargando => "Comprobando…", "Checking…";
    DlgSegunda => "Elige la carpeta de la segunda copia", "Choose the second copy folder";
    DlgSegundaDentro => "Elige una carpeta fuera de la copia principal: dentro de ella no protege nada.", "Choose a folder outside the main backup: inside it, it protects nothing.";
    DlgSegundaMismo => "Esa carpeta está en el mismo disco que la copia. Si el disco falla, se pierden las dos. ¿Usarla de todos modos?", "That folder is on the same disk as the backup. If the disk fails, both are lost. Use it anyway?";
    HerrRecuperar => "Recuperar la copia", "Recover the backup";
    HerrRecuperarSub => "Reconstruye el registro, repara archivos y baja solo lo que falta", "Rebuilds the registry, repairs files, and downloads only what is missing";
    DlgRecuperar => "iCopy revisará todos los archivos de la carpeta, reparará los dañados y descargará solo lo que falte. No borra nada. Puede tardar. ¿Empezar?", "iCopy will check every file in the folder, repair damaged ones, and download only what is missing. Nothing is deleted. It may take a while. Start?";
    FotosOcultas => "Ocultas", "Hidden";
    FotoOculta => "Oculta", "Hidden";
    AvMotorFallo => "La copia se detuvo por un error inesperado. iCopy la reintentará en {m} min.", "The backup stopped because of an unexpected error. iCopy will try again in {m} min.";
    AvMotorFalloManual => "La copia se detuvo por un error inesperado. Pulsa Copiar ahora para seguir.", "The backup stopped because of an unexpected error. Choose Copy now to continue.";
    AvConfigRestaurada => "Tus ajustes estaban dañados y se recuperaron de la última copia.", "Your settings were damaged and were restored from the last copy.";
    DlgConfigPerdida => "Los ajustes de iCopy están dañados y no hay una copia. Tus fotos no se han tocado: elige la misma carpeta e inicia sesión de nuevo.

El archivo dañado quedó guardado en:
{f}", "iCopy settings are damaged and there is no copy. Your photos were not touched: choose the same folder and sign in again.

The damaged file was kept at:
{f}";
    DlgConfigIlegible => "iCopy no puede leer sus ajustes y se cerrará para no perderlos.

{e}", "iCopy cannot read its settings and will close so they are not lost.

{e}";
    OcultasTit => "Fotos ocultas", "Hidden photos";
    OcultasCopiar => "Copiar las fotos ocultas", "Back up hidden photos";
    OcultasCopiarSub => "Si no, solo en iCloud. Las ya guardadas siguen en el PC.", "If off, only in iCloud. Those already saved stay on the PC.";
    OcultasLiberar => "Incluirlas al liberar espacio", "Include them when freeing up space";
    OcultasLiberarSub => "Si no, nunca se borran de iCloud.", "If off, they are never deleted from iCloud.";
    AsOcultasQuedan => "Fotos ocultas que se quedan en iCloud, como elegiste: {n}", "Hidden photos staying in iCloud, as you chose: {n}";
    LogsSoloProblemas => "Solo problemas", "Only problems";
    LogsSinProblemas => "Ningún problema en los registros recientes.", "No problems in the recent logs.";
    ActividadCargando => "Cargando…", "Loading…";
    AccBorrarBusqueda => "Borrar la búsqueda", "Clear search";
    AccMesAnterior => "Ir al mes anterior", "Go to the previous month";
    AccMesSiguiente => "Ir al mes siguiente", "Go to the next month";
    AccVerMeses => "Ver los meses de {y}", "Show the months of {y}";
    AccOrden => "Qué liberar primero", "What to free first";
    AccVideo => "vídeo", "video";
    AccFavorita => "favorita", "favorite";
    AccMantener => "Mantén pulsada la barra espaciadora durante 2 segundos. Suéltala para cancelar.", "Hold the space bar for 2 seconds. Release it to cancel.";
    AuditCounts => "Correctos: {ok} · No encontrados: {missing} · Con otros problemas: {bad}", "OK: {ok} · Not found: {missing} · Other issues: {bad}";
    VerifyCancel => "Cancelar", "Cancel";
    SummaryLabel => "Resumen", "Summary";
    SummaryDescription => "Cómo fue la última copia", "How the last backup went";
    SummaryEmpty => "El resumen aparecerá aquí después de tu primera copia.", "The summary will show up here after your first backup.";
    SummaryErrors => "Últimos problemas (hasta 20):", "Latest issues (up to 20):";
    RoundStageSummary => "Inventariados: {listed}\nCopias válidas registradas en el ámbito: {valid}\nDescargados: {downloaded}\nValidados ahora: {copied}\nFallidos: {failed} · Aplazados: {deferred}\nPendientes: {pending}\nPróxima comprobación: {next}", "Inventoried: {listed}\nRecorded valid copies in scope: {valid}\nDownloaded: {downloaded}\nValidated now: {copied}\nFailed: {failed} · Deferred: {deferred}\nPending: {pending}\nNext check: {next}";
    LibTabVerificarOtra => "Comprobar otra carpeta", "Check another folder";
    LibTabBorrados => "Historial de borrados", "Deletion history";
    LibTabHistorial => "Puedes deshacerlo durante 30 días", "You can undo these for 30 days";
    LibTabRestaurar => "Restaurar", "Restore";
    LibTabRestaurarConf => "¿Confirmar?", "Confirm?";
    LibTabCuenta => "Cuenta activa: {c}", "Active account: {c}";
    LibTabProtegidos => "{n} quedan ({b})", "{n} stay ({b})";
    LibTabMetaRapida => "Meta rápida:", "Quick goal:";
    LibTabMetaMayor => "Mayores", "Largest";
    LibTabMetaAntiguo => "Antiguos", "Oldest";
    LibTabSinElegibles => "Nada aún", "Nothing yet";
    LibTabVerProgreso => "Ver progreso", "View progress";
    LibTabAbrirIcloud => "iCloud Fotos ↗", "iCloud Photos ↗";
    AsModoMeta => "Liberar una cantidad exacta", "Free up a set amount";
    AsOrdenAntiguos => "Antiguos", "Oldest";
    AsOrdenMayores => "Mayores", "Largest";
    AsFiltroTodo => "Todo", "All";
    AsFiltroVideos => "Vídeos", "Videos";
    AsFiltroFotos => "Fotos", "Photos";
    AsMarcarTodos => "Todos", "All";
    AsLimpiarSel => "Ninguno", "None";
    AsManteniendo => "Liberando en {s} s…", "Freeing in {s} s…";
    AsSeg1 => "Tus copias en el PC no se borran nunca", "The copies on your PC are never deleted";
    AsSeg2 => "En iCloud pasan 30 días en «Eliminado recientemente» antes de desaparecer", "In iCloud they stay in “Recently Deleted” for 30 days";
    AsSeg3 => "Los últimos 30 días y la Fototeca Compartida no se tocan", "The last 30 days and the Shared Library stay untouched";
    CuentasSyncTodas => "Copiar todas las cuentas", "Back up all accounts";
    AjustesFiltroMedia => "Qué guardar", "What to save";
    AjustesMediaTodos => "Fotos y vídeos", "Photos and videos";
    AjustesMediaFotos => "Solo fotos", "Photos only";
    AjustesMediaVideos => "Solo vídeos", "Videos only";
    AjustesMediaSinLive => "Sin vídeo Live Photo", "No Live Photo video";
    AjustesReservaDisco => "Espacio libre mínimo", "Minimum free space";
    AjustesHorasSilencio => "Horario de descanso", "Quiet hours";
    AjustesVerifPeriodica => "Comprobación automática", "Automatic check-up";
    AjustesAlertaLiberar => "Aviso para liberar espacio", "Free-up reminder";
    AjustesNotificaciones => "Notificaciones", "Notifications";
    AjustesNotifTodas => "Todas", "All";
    AjustesNotifErrores => "Solo problemas", "Issues only";
    AjustesNotifNo => "Desactivadas", "Off";
    AjustesServidor => "Región de iCloud", "iCloud region";
    AjustesIdioma => "Idioma", "Language";
    AjustesIdiomaAuto => "Automático", "Auto";
    BotExportarDiag => "Exportar", "Export";
    BotDiagExportado => "¡Exportado!", "Exported!";
    AvEspacioLiberable => "Puedes liberar {b} en iCloud: ya están a salvo en tu PC.", "You can free up {b} in iCloud: it's already safe on your PC.";
    AjustesTitulo => "Ajustes", "Settings";
    AjustesSub => "Configúralo una vez y olvídate.", "Set it once and forget it.";
    AjustesAutoCheck => "Buscar fotos nuevas", "Look for new photos";
    AjustesAuto => "Automático", "Automatic";
    AjustesManual => "Cuando yo lo pida", "When I ask";
    AjustesIntervalo => "Frecuencia", "Frequency";
    AjustesAutoSave => "Guardar lo nuevo", "Save new items";
    AjustesAutoSaveOn => "Automático", "Automatic";
    AjustesAutoSaveOff => "Cuando yo lo pida", "When I ask";
    AjustesConcurrencia => "Descargas a la vez", "Downloads at once";
    AjustesAlcance => "Qué guardar en este PC", "What to save locally";
    AjustesTodo => "Toda mi fototeca", "My whole library";
    AjustesPeriodos => "Solo algunos periodos", "Only some periods";
    AjustesPeriodosPlaceholder => "Ej: 2026, 2025-11, 2025-12 o 2024-01..2024-06", "e.g. 2026, 2025-11, 2025-12 or 2024-01..2024-06";
    AjustesPeriodosOk => "{n} mes(es) elegidos", "{n} month(s) chosen";
    AjustesRapidoEsteAnio => "+ Este año", "+ This year";
    AjustesRapidoAnioAnt => "+ Año ant.", "+ Last year";
    AjustesRapido3Meses => "+ 3 meses", "+ Last 3 mo";
    AjustesRapidoLimpiar => "Limpiar", "Clear";
    AjustesPeriodosSinCheck => "Busca en iCloud para elegir entre tus años y meses.", "Check iCloud to choose from your years and months.";
    AjustesBotComprobar => "Actualizar lista", "Refresh list";
    AjustesPeriodosDisponibles => "Haz clic en un año, o en › para ver sus meses", "Click a year to choose it, or › to see its months";
    AjustesPeriodosMesesDe => "Meses de {y}", "Months of {y}";
    AjustesInicioWin => "Abrir con Windows", "Open with Windows";
    AjustesActAuto => "Actualizaciones automáticas", "Automatic updates";
    AjustesSi => "Activado", "On";
    AjustesNo => "Desactivado", "Off";
    BotGuardarAjustes => "Guardar cambios", "Save changes";
    BotAjustesGuardados => "¡Guardado!", "Saved!";
    BotRestablecer => "Volver a lo recomendado", "Restore defaults";
    LogsTitulo => "Logs de procesos", "Process logs";
    LogsFuenteApp => "Aplicación", "App";
    LogsFuentePuente => "Conexión", "Connection";
    LogsVacio => "Aún no hay actividad. Aparecerá aquí cuando empiece la copia.", "No activity yet. It will show up here once the backup starts.";
    LogsSinArchivo => "Aún no hay archivo de registro", "No log file yet";
    BotActualizar => "Actualizar", "Refresh";
    BotCopiarLogs => "Copiar", "Copy";
    BotLogsCopiados => "¡Copiado!", "Copied!";
    BotLimpiarLogs => "Limpiar", "Clear";
    CuentasTitulo => "Cuentas", "Accounts";
    CuentasSub => "Una carpeta para cada cuenta, sin mezclar nada.", "A separate folder for each account.";
    CuentasVacio => "Añade tu cuenta de iCloud para empezar a guardar tus fotos.", "Add your iCloud account to start saving your photos.";
    CuentasActiva => "En uso", "In use";
    CuentasUsar => "Usar esta", "Use this";
    CuentasDestino => "Tus fotos se guardan en", "Your photos are saved in";
    CuentasSinDestino => "Elige una carpeta", "Choose a folder";
    BotAnadirCuenta => "Añadir cuenta", "Add account";
    BotIniciarSesion => "Iniciar sesión", "Sign in";
    BotCerrarSesion => "Cerrar sesión", "Sign out";
    BotCambiarDestino => "Cambiar carpeta…", "Change folder…";
    AyudaTitulo => "Ayuda", "Help";
    AyudaDesc => "Todo iCopy en cuatro pasos.", "All of iCopy in four steps.";
    AyudaComoTitulo => "Por dónde empezar", "Where to start";
    AyudaPaso1 => "Elige dónde guardar tus fotos e inicia sesión en iCloud. ¿Varias cuentas? Añádelas todas aquí.", "Choose where to save your photos and sign in to iCloud. More than one account? Add them all here.";
    AyudaPaso2 => "Mira cómo va la copia, páusala o continúa cuando quieras. Puedes cerrar la ventana: sigue trabajando.", "See how the backup is going, pause it or resume it anytime. Close the window if you like: it keeps working.";
    AyudaPaso3 => "Decide qué guardar, cada cuánto buscar fotos nuevas y qué avisos quieres recibir.", "Decide what to save, how often to look for new photos, and which notifications you get.";
    AyudaPaso4 => "Recupera espacio en iCloud con lo que ya está en tu PC. Siempre revisas antes de borrar.", "Get iCloud space back from what's already on your PC. You always review before deleting.";
    AyudaAdp => "¿Usas Protección avanzada de datos? En el iPhone, activa «Acceder a los datos de iCloud en la web».", "Using Advanced Data Protection? On your iPhone, turn on “Access iCloud Data on the Web”.";
    CopiaModoAuto => "Cada {h} h", "Every {h} h";
    CopiaModoManual => "Manual", "Manual";
    CopiaModoSoloListar => "Solo busca, no guarda", "Looks only, doesn't save";
    CopiaAlcanceTodo => "Toda la fototeca", "Full library";
    CopiaAlcancePeriodos => "Periodos: {p}", "Periods: {p}";
    CopiaCarpeta => "Tus fotos están en", "Your photos are in";
    CopiaAbrir => "Abrir ↗", "Open ↗";
    CuentasSyncTodasDesc => "Una tras otra, sin que tengas que cambiar de cuenta.", "One after another, without switching accounts.";
    CuentasSecLista => "Tus cuentas", "Your accounts";
    LibSecResumen => "Estado de tu espacio en iCloud", "Your iCloud storage overview";
    LibSecModos => "¿Cuánto quieres liberar?", "How much do you want to free up?";
    AjustesSecSync => "Copia automática", "Automatic backup";
    AjustesSecAlcance => "Qué parte de tu fototeca", "Which part of your library";
    AjustesSecAlmacen => "Archivos y espacio", "Files and space";
    AjustesSecApp => "Aplicación", "App";
    AjustesTodoSub => "Recomendado: nada se queda fuera", "Recommended: nothing left out";
    AjustesPeriodosSub => "Elige los años o meses", "Choose the years or months";
    AjustesDescAutoCheck => "En segundo plano, o solo cuando pulses el botón.", "In the background, or only when you press the button.";
    AjustesDescIntervalo => "Cada cuánto buscamos fotos nuevas en iCloud.", "How often we look for new photos in iCloud.";
    AjustesDescIntervaloOff => "Se usa cuando la búsqueda es automática.", "Used when the search is automatic.";
    AjustesDescAutoSave => "Descarga al encontrarlo, o espera a que lo pidas.", "Download as soon as it's found, or wait for you.";
    AjustesDescConcurrencia => "Más descargas van más rápido si tu internet lo permite.", "More downloads go faster if your internet allows it.";
    AjustesDescFiltroMedia => "Puedes dejar fuera los vídeos o el clip de las Live Photos.", "You can leave out videos or the Live Photo clip.";
    AjustesDescReservaDisco => "Pausamos la copia antes de llenar tu disco.", "We pause the backup before your disk fills up.";
    AjustesDescHorasSilencio => "Sin copias automáticas durante estas horas.", "No automatic backups during these hours.";
    AjustesDescVerifPeriodica => "Revisamos que tus archivos sigan intactos.", "We make sure your files are still intact.";
    AjustesDescAlertaLiberar => "Te avisamos cuando valga la pena liberar espacio.", "We tell you when it's worth freeing up space.";
    AjustesDescNotif => "Qué avisos de Windows quieres ver.", "Which Windows notifications you want to see.";
    AjustesDescServidor => "Cambia a icloud.com.cn solo si tu cuenta es de China continental.", "Use icloud.com.cn only for mainland China accounts.";
    AjustesDescIdioma => "El idioma de toda la aplicación.", "The language of the whole app.";
    AjustesDescInicioWin => "Empieza a cuidar tus fotos al encender el PC.", "Starts looking after your photos when your PC turns on.";
    AjustesDescActAuto => "Se instalan solas, sin interrumpir una copia.", "They install on their own, never during a backup.";
    AjustesSinGuardar => "Cambios sin guardar", "Unsaved changes";
    LogsSubApp => "Todo lo que iCopy hizo, paso a paso", "Everything iCopy did, step by step";
    LogsSubPuente => "La conversación entre iCopy y iCloud", "The conversation between iCopy and iCloud";
    LogsLineas => "{n} líneas", "{n} lines";
    AyudaIr => "Ir →", "Open →";
    AsFiltroEtq => "Incluir:", "Include:";
    LibPaso1 => "Elige qué liberar", "Choose what to free";
    LibPaso2 => "Revisa la lista", "Review the list";
    LibPaso3 => "Mantén para confirmar", "Hold to confirm";
    LibMetaTit => "Solo un poco", "Just a little";
    LibMetaSub => "Elegimos por ti.", "We'll pick the files for you.";
    LibElegirPill => "Elegir ›", "Choose ›";
    LibVerificadosPill => "{n} archivos ya a salvo en tu PC", "{n} files already safe on your PC";
    LibSecHistorial => "Liberado hace poco", "Recently freed";
    AsModoDiasSub => "Lo anterior al tiempo que elijas sale de iCloud.", "Anything older than the time you choose leaves iCloud.";
    AsModoMetaSub => "Dinos cuántos GB necesitas y elegimos los archivos.", "Tell us how many GB you need and we pick the files.";
    AsModoAniosSub => "Marca exactamente qué se va y qué se queda.", "Mark exactly what goes and what stays.";
    AsHintBorrar => "Lo que marques saldrá de iCloud. Los últimos 30 días se quedan.", "What you check leaves iCloud. The last 30 days stay.";
    AsHintConservar => "Lo que marques se queda en iCloud. El resto se libera.", "What you check stays in iCloud. The rest is freed up.";
    NavSecPrincipal => "MENÚ", "MENU";
    NavSecSistema => "GENERAL", "GENERAL";
    DashTitulo => "Inicio", "Home";
    DashSub => "Tus fotos de iCloud, a salvo en tu PC.", "Your iCloud photos, safe on your PC.";
    DashBiblioteca => "Tu fototeca", "Your library";
    DashProtegidos => "archivos a salvo", "files safe";
    DashChartTit => "Tu fototeca por año", "Your library by year";
    DashChartSalvos => "En este PC", "On this PC";
    DashChartFaltan => "Solo en iCloud", "Only in iCloud";
    DashKpiProgreso => "Estado de la copia", "Backup status";
    DashKpiActividad => "Actividad", "Activity";
    DashKpiLiberar => "Para liberar", "To free up";
    DashKpiListado => "Revisado", "Last check";
    DashKpiAbrir => "Ver opciones ↗", "View options ↗";
    MenuAuto => "Iniciar con Windows", "Start with Windows";
    MenuAutoMac => "Abrir al iniciar sesión", "Open at login";
    MenuBuscarAct => "Buscar actualizaciones", "Check for updates";
    MenuActualizarA => "Reiniciar y actualizar a {v}", "Restart and update to {v}";
    MenuActAuto => "Actualizar automáticamente", "Update automatically";
    MenuSalir => "Salir", "Quit";
    DlgDestino => "icopia: elige dónde guardar las fotos", "icopia: choose where to save the photos";
    DlgNuevoDestino => "icopia: nueva carpeta destino", "icopia: new destination folder";
    // Notifications
    AvCopiados => "{n} archivos nuevos guardados en tu PC", "{n} new files saved on your PC";
    AvSesion => "La sesión de iCloud caducó. Menú del icono → Iniciar sesión en iCloud…", "Your iCloud session expired. Icon menu → Sign in to iCloud…";
    AvSinEspacio => "No queda espacio en {d}", "No space left on {d}";
    AvCopiaEnMarcha => "Hay una copia en marcha. Inténtalo cuando termine.", "A backup is running. Try again when it finishes.";
    AvVerificado => "Todo en orden: {n} archivos intactos", "All good: {n} files intact";
    AvDanados => "{n} archivos dañados o ausentes; se volverán a descargar", "{n} files damaged or missing; they'll be downloaded again";
    AvNoVerificado => "No se pudo verificar: {e}", "Couldn't verify: {e}";
    AvRenovando => "Renovando enlaces ({n})…", "Renewing links ({n})…";
    AvLiberado => "Espacio liberado: {b} ({n} elementos). Vacía «Eliminado recientemente» en el iPhone para recuperarlo.", "Space freed up: {b} ({n} items). Empty “Recently Deleted” on your iPhone to get it back.";
    AvLiberarFallo => "No se pudo liberar espacio: {e}", "Couldn't free up space: {e}";
    AvActTitulo => "Actualización de iCopy", "iCopy update";
    AvActLista => "iCopy {v} está lista. Se instalará cuando no esté copiando.", "iCopy {v} is ready. It will install when nothing is being copied.";
    AvActListaManual => "iCopy {v} está lista. Menú del icono → Reiniciar y actualizar.", "iCopy {v} is ready. Icon menu → Restart and update.";
    AvActAlDia => "Tienes la última versión ({v}).", "You have the latest version ({v}).";
    AvActError => "No se pudo buscar la actualización: {e}", "Couldn't check for updates: {e}";
    AvActFalloInstalar => "No se pudo instalar iCopy {v}. La copia sigue con la versión actual.", "Couldn't install iCopy {v}. Copying continues with the current version.";
    AvActLiberando =>"Se actualizará al terminar de liberar espacio.", "It will update after freeing up space finishes.";
    AvRestaurados =>"Restaurados {n} elementos en iCloud", "Restored {n} items in iCloud";
    // Sign-in
    LogVentana => "Iniciar sesión · icopia", "Sign in · icopia";
    LogTitulo => "Inicia sesión en iCloud", "Sign in to iCloud";
    LogSubCred => "Usa tu Apple ID. La contraseña solo se envía a Apple; icopia no la guarda.", "Use your Apple ID. The password is only sent to Apple; icopia doesn't store it.";
    LogSubCodigo => "Escribe el código de 6 dígitos que apareció en tu iPhone.", "Enter the 6-digit code that appeared on your iPhone.";
    LogComprobando => "Comprobando tu sesión…", "Checking your session…";
    LogComprobandoSub => "Mirando si la sesión de {id} sigue activa…", "Checking whether {id}'s session is still active…";
    LogYa => "Ya tienes sesión iniciada", "You're already signed in";
    LogYaSub => "Sesión activa como {id}. icopia te avisará cuando caduque.", "Signed in as {id}. icopia will let you know when it expires.";
    LogAppleId => "Apple ID", "Apple ID";
    LogContrasena => "Contraseña", "Password";
    LogCodigo => "Código de verificación", "Verification code";
    LogCancelar => "Cancelar", "Cancel";
    LogEntrar => "Entrar", "Sign in";
    LogVerificar => "Verificar", "Verify";
    LogCambiar => "Cambiar de cuenta", "Use another account";
    LogCerrar => "Cerrar", "Close";
    LogFaltaId => "Escribe tu Apple ID.", "Enter your Apple ID.";
    LogFaltaPw => "Escribe la contraseña.", "Enter the password.";
    LogConectando => "Conectando con Apple…", "Connecting to Apple…";
    LogSeisDigitos => "El código son 6 dígitos.", "The code is 6 digits.";
    LogVerificando => "Verificando el código…", "Verifying the code…";
    LogCaducada => "Tu sesión caducó. Vuelve a escribir la contraseña.", "Your session expired. Enter the password again.";
    LogNoComprobada => "No pude comprobar la sesión: {m}", "Couldn't check the session: {m}";
    LogHecho => "Sesión iniciada. Dura unos 2 meses; icopia te avisará cuando caduque.", "Signed in. It lasts about 2 months; icopia will let you know when it expires.";
    LogCodigoEnviado => "Apple ha enviado un código a tu iPhone.", "Apple sent a code to your iPhone.";
    LogNoGuardada => "No pude guardar la configuración: {e}", "Couldn't save the settings: {e}";
    LogEmpezar => "Vuelve a empezar.", "Start again.";
    LogIncorrectos => "Apple ID o contraseña incorrectos", "Wrong Apple ID or password";
    LogSinConexion => "No pude conectar con Apple: {e}", "Couldn't connect to Apple: {e}";
    LogDemasiados => "Demasiados códigos incorrectos. Vuelve a empezar.", "Too many wrong codes. Start again.";
    LogCodigoMal => "Código incorrecto, prueba otra vez.", "Wrong code, try again.";
    LogNoVerificado => "No pude verificar el código: {e}", "Couldn't verify the code: {e}";
    LogNoValida => "La sesión no quedó válida: {e}", "The session isn't valid: {e}";
    // Free-up-space wizard
    AsVentana => "Liberar espacio en iCloud", "Free up iCloud space";
    AsPaso1 => "Elegir", "Choose";
    AsPaso2 => "Revisar", "Review";
    AsPaso3 => "Confirmar", "Confirm";
    AsPaso4 => "En marcha", "Running";
    AsPaso5 => "Resultado", "Result";
    AsElegirSub => "Elige qué borrar de iCloud. Solo entra lo que ya está a salvo en tu PC.", "Choose what to delete from iCloud. Only what's already safe on your PC is included.";
    AsModoDias => "Conservar lo más reciente", "Keep the most recent";
    AsModoAnios => "Elegir años y meses", "Choose years and months";
    AsAccionBorrar => "Borrar", "Delete";
    AsAccionConservar => "Conservar", "Keep";
    AsTodosAnios => "← Años", "← All years";
    AsTodoElAnio => "Todo el año", "Whole year";
    AsLimpiarAnio => "Quitar año", "Clear year";
    AsParcial => "{n} mes(es)", "{n} mo";
    AsUltimos => "Conservar los últimos:", "Keep the last:";
    Preset30 => "30 días", "30 days";
    Preset90 => "3 meses", "3 months";
    Preset180 => "6 meses", "6 months";
    Preset365 => "1 año", "1 year";
    Preset730 => "2 años", "2 years";
    Preset1095 => "3 años", "3 years";
    AsAnioCifras => "{n} · {b}", "{n} · {b}";
    AsSinInventario => "Podrás elegir cuando termine la primera copia.", "You'll be able to choose once the first backup finishes.";
    AsSeLiberaran => "Se liberarán ~{n} elementos · {b}", "~{n} items will be freed up · {b}";
    AsNadaSeleccionado => "Con esta selección no hay nada que liberar", "Nothing to free up with this selection";
    AsRango => "De {desde} a {hasta}", "From {desde} to {hasta}";
    AsNoSeTocan => "Se quedan en iCloud:", "Staying in iCloud:";
    AsTodoCopiado => "Todo lo que elegiste ya está a salvo en tu PC", "Everything you chose is already safe on your PC";
    AsExclNoCopiados => "{n} sin copiar aún", "{n} not copied yet";
    AsExclCompartida => "{n} de la Fototeca Compartida", "{n} in the Shared Library";
    AsExclNoLiberables => "{n} que icopia aún no sabe copiar", "{n} icopia can't copy yet";
    AsExclRecientes => "{n} añadidos hace menos de 30 días", "{n} added less than 30 days ago";
    AsAtipicos => "{n} con formato poco común, ya comprobados", "{n} in an unusual format, checked";
    AsCancelar => "Cancelar", "Cancel";
    AsRevisarBtn => "Revisar", "Review";
    AsAtras => "Atrás", "Back";
    AsContinuar => "Continuar", "Continue";
    AsRevisandoTit => "Revisando antes de borrar", "Double-checking before deleting";
    AsRevisandoSub => "Volvemos a leer iCloud y comprobamos cada archivo en tu PC. Todavía no se borra nada.", "We read iCloud again and check every file on your PC. Nothing is deleted yet.";
    AsListoTit => "Listo para liberar", "Ready to free up";
    AsListoLinea => "{n} elementos · {b}", "{n} items · {b}";
    AsReverificados => "Los {n} archivos de tu PC están completos e intactos", "All {n} files on your PC are complete and intact";
    AsExcluidosReverif => "{n} se quedan en iCloud: su copia falló y se volverá a descargar", "{n} stay in iCloud: their copy failed and will be downloaded again";
    AsNadaQueLiberar => "No hay nada que liberar con esta opción", "Nothing to free up with this option";
    AsVerLista => "Ver lista", "View list";
    AsAbrirCarpetas => "Abrir carpeta", "Open folder";
    AsRevisionFallo => "No se pudo revisar: {e}", "Couldn't review: {e}";
    LibSecHerramientas => "Más opciones", "More options";
    LibHerrCarpetaSub => "¿Moviste fotos a otro disco? Comprueba que estén bien.", "Moved photos to another drive? Make sure they're fine.";
    LibHerrResetSub => "Vuelve a leer todos tus archivos. No borra nada.", "Reads all your files again. Deletes nothing.";
    LibHerrBorradosSub => "La lista completa de lo que borraste de iCloud con iCopy.", "The full list of what you deleted from iCloud with iCopy.";
    LibItems => "{n} elementos", "{n} items";
    AsPlanVencido => "La revisión ha caducado", "The review has expired";
    AsPlanVencidoTexto => "Pasó demasiado tiempo sin confirmar y iCloud o tu PC pueden haber cambiado. No se borró nada. Vuelve atrás y revisa de nuevo.", "It wasn't confirmed in time, and iCloud or your PC may have changed. Nothing was deleted. Go back and review again.";
    AsConfirmarTit => "Confirma para liberar {b}", "Confirm to free up {b}";
    AsConfirmarTexto => "{n} elementos pasarán a «Eliminado recientemente» en iCloud, también en tu iPhone y tus otros dispositivos. Las copias de tu PC no se tocan.", "{n} items will move to “Recently Deleted” in iCloud, also on your iPhone and other devices. The copies on your PC aren't touched.";
    AsEntiendo => "Entiendo que salen de iCloud y que tengo 30 días para recuperarlos", "I understand they leave iCloud and I have 30 days to recover them";
    AsMantener => "Liberar {b}", "Free up {b}";
    AsMantenerAyuda => "Mantén pulsado 2 segundos (o la barra espaciadora)", "Press and hold for 2 seconds (or the space bar)";
    AsMantenerMarca => "Marca la casilla para continuar", "Tick the box to continue";
    AsEnMarchaTit => "Liberando espacio en iCloud", "Freeing up iCloud space";
    AsEnMarchaSub => "Puedes cerrar esta ventana. Seguimos en segundo plano.", "You can close this window. We'll keep going in the background.";
    AsPausar => "Pausar", "Pause";
    AsReanudar => "Reanudar", "Resume";
    AsCancelarBorrado => "Cancelar", "Cancel";
    AsCancelando => "Cancelando tras el lote en curso…", "Cancelling after the current batch…";
    AsResultadoTit => "Liberados {b}", "Freed up {b}";
    AsResultadoCancelado => "Cancelado: liberados {b}", "Cancelled: freed up {b}";
    AsResultadoElementos => "{n} elementos movidos a «Eliminado recientemente»", "{n} items moved to “Recently Deleted”";
    AsResultadoFallidos => "{n} no se pudieron borrar; se reintentarán la próxima vez", "{n} couldn't be deleted; they'll be retried next time";
    AsResultadoVaciar => "Para recuperar el espacio ya: en el iPhone, Fotos → Álbumes → Eliminado recientemente → Eliminar todo.", "To get the space back now: on your iPhone, Photos → Albums → Recently Deleted → Delete All.";
    AsResultadoNada => "No se borró nada", "Nothing was deleted";
    AsVerBorrados => "Historial de borrados", "Deletion history";
    AsRestaurar => "Restaurar este borrado", "Restore this deletion";
    AsRestaurarSeguro => "Pulsa otra vez para restaurar", "Click again to restore";
    AsRestaurando => "Restaurando…", "Restoring…";
    AsRestaurados => "Restaurados {n} elementos", "Restored {n} items";
    AsRestauradosFallos => "Restaurados {n}; {f} no se pudieron restaurar", "Restored {n}; {f} couldn't be restored";
    AsRestaurarFallo => "No se pudo restaurar: {e}", "Couldn't restore: {e}";
    AsCerrar => "Cerrar", "Close";
    AsOcupado => "El borrado anterior aún no ha terminado", "The previous deletion hasn't finished yet";
}

#[cfg(test)]
mod tests {
    use super::*;

    fn huecos(s: &str) -> Vec<&str> {
        let mut v: Vec<&str> = s.match_indices('{').filter_map(|(i, _)| s[i + 1..].split_once('}').map(|(k, _)| k)).collect();
        v.sort();
        v
    }

    #[test]
    fn todas_las_claves_estan_en_los_dos_idiomas_con_los_mismos_huecos() {
        assert!(T::TODAS.len() > 150);
        for c in T::TODAS {
            let (es, en) = (c.en(Idioma::Es), c.en(Idioma::En));
            assert!(!es.trim().is_empty() && !en.trim().is_empty(), "{c:?}");
            assert_eq!(huecos(es), huecos(en), "{c:?}");
            let pt = c.en(Idioma::Pt);
            assert!(!pt.trim().is_empty(), "{c:?}");
            assert_eq!(huecos(pt), huecos(en), "{c:?} (pt)");
        }
    }

    #[test]
    fn idioma_detectado_y_forzado() {
        assert_eq!(Idioma::desde_langid(0x0C0A), Idioma::Es); // es-ES
        assert_eq!(Idioma::desde_langid(0x080A), Idioma::Es); // es-MX
        assert_eq!(Idioma::desde_langid(0x0409), Idioma::En);
        assert_eq!(Idioma::desde_langid(0x040C), Idioma::En, "francés → inglés");
        assert_eq!(Idioma::desde_codigo("EN-us"), Some(Idioma::En));
        assert_eq!(Idioma::desde_codigo("xx"), None);
        assert_eq!(idioma(), Idioma::Es);
        con_idioma(Idioma::En, || {
            assert_eq!(t(T::MenuSalir), "Quit");
            assert_eq!(miles(1_234_567), "1,234,567");
            assert_eq!(decimal1(16.14), "16.1");
            assert_eq!(tf(T::HaceMin, &[("n", &5)]), "5 min ago");
        });
        assert_eq!(miles(1_234_567), "1.234.567");
        assert_eq!(decimal1(16.14), "16,1");
        assert_eq!(tf(T::ParBytes, &[("a", &"1"), ("b", &"2"), ("u", &"GB")]), "1 de 2 GB");
    }

    #[test]
    fn meses_segun_idioma() {
        let t0 = chrono::NaiveDate::from_ymd_opt(2019, 3, 15).unwrap().and_hms_opt(12, 0, 0).unwrap().and_local_timezone(chrono::Local).unwrap().timestamp();
        assert_eq!(mes_anio(t0), "mar 2019");
        assert_eq!(con_idioma(Idioma::En, || mes_anio(t0)), "Mar 2019");
    }
}
