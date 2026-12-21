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
                    (k, Idioma::Pt) => pt_text(k).unwrap_or_else(|| k.en(Idioma::En)),
                }
            }
        }
    };
}

fn pt_text(k: T) -> Option<&'static str> {
    Some(match k {
        T::IndVivo => "Ao vivo",
        T::IndAlDia => "Em dia",
        T::IndEspera => "Aguardando",
        T::IndPausa => "Pausado",
        T::IndSesion => "Entrar",
        T::IndAtencion => "Atenção",
        T::IndError => "Erro",
        T::BotPausar => "Pausar",
        T::BotReanudar => "Retomar",
        T::BotRevisar => "Verificar agora",
        T::BotSesion => "Entrar",
        T::BotCarpeta => "Abrir pasta",
        T::BotLiberar => "Liberar espaço",
        T::FilaAhora => "Agora",
        T::FilaListado => "Última leitura do iCloud",
        T::FilaErrores => "Erros",
        T::TabCopia => "Backup",
        T::TabCuentas => "Contas",
        T::TabLiberar => "Liberar",
        T::TabAjustes => "Ajustes",
        T::TabLogs => "Logs",
        T::TabAyuda => "Ajuda",
        T::CuentasTitulo => "Contas do iCloud",
        T::CuentasSub => "Cada conta salva suas fotos e registro em sua própria pasta.",
        T::CuentasVacio => "Nenhuma conta salva. Clique em “Adicionar conta” para começar.",
        T::CuentasActiva => "Ativa",
        T::CuentasUsar => "Usar",
        T::CuentasDestino => "Pasta base",
        T::CuentasSinDestino => "Não configurada",
        T::BotAnadirCuenta => "Adicionar conta",
        T::BotIniciarSesion => "Entrar",
        T::BotCerrarSesion => "Sair",
        T::BotCambiarDestino => "Mudar pasta…",
        T::CuentasSyncTodas => "Sincronizar todas",
        T::LibTabTitulo => "Liberar espaço no iCloud",
        T::LibTabSub => "Libera espaço apagando do iCloud apenas fotos já copiadas e verificadas neste PC.",
        T::LibTabListo => "Pronto para liberar agora",
        T::LibTabListoCifras => "{n} itens verificados · {b}",
        T::LibTabNada => "Nenhum arquivo pronto para liberar ainda (aguarde o backup ou os 30 dias).",
        T::LibTabOptDescargado => "Tudo que foi baixado",
        T::LibTabOptDescargadoSub => "Apaga do iCloud tudo já verificado neste PC (mantém últimos 30 dias)",
        T::LibTabOptVideos => "Vídeos grandes primeiro",
        T::LibTabOptVideosSub => "Libera somente vídeos já verificados no PC (recupera espaço rápido)",
        T::LibTabDesglose => "{p} fotos ({pb}) · {v} vídeos ({vb})",
        T::LibTabDiasRestantes => "Restam {d}d",
        T::LibTabVerifInline => "Verificando cópia local: {p}% ({d} de {t})",
        T::AsLote => "Lote",
        T::AsLoteVal => "{cur} de {tot}",
        T::AsVelocidad => "Velocidade",
        T::AsRestante => "Tempo restante",
        T::AsLiberadoHastaAhora => "Liberado até agora",
        T::AsApplePausaBanner => "A Apple limitou temporariamente a velocidade — retomando automaticamente em {d}. Você pode continuar em segundo plano.",
        T::AsSegundoPlano => "Continuar em 2º plano",
        T::AsAbrirIcloud => "Abrir iCloud Fotos",
        T::AsTopPeriodos => "Maiores períodos: {s}",
        T::LibTabOptPeriodos => "Somente períodos baixados",
        T::LibTabOptPeriodosSub => "Libera apenas os períodos configurados em Ajustes ({p})",
        T::LibTabOpt6Meses => "Manter últimos 6 meses",
        T::LibTabOpt6MesesSub => "Libera tudo anterior a 6 meses já verificado no PC",
        T::LibTabOpt1Anio => "Manter último ano",
        T::LibTabOpt1AnioSub => "Libera tudo anterior a 1 ano já verificado no PC",
        T::LibTabOptPersonal => "Escolher anos e meses…",
        T::LibTabOptPersonalSub => "Escolha manualmente quais anos/meses apagar ou manter no iCloud",
        T::LibTabSeguridad => "Seguro: re-verifica no disco antes de apagar · nunca apaga do PC · mantém últimos 30 dias e Fototeca Compartilhada.",
        T::LibTabAbrirAsistente => "Abrir assistente…",
        T::LibTabVerificar => "Verificar cópia",
        T::SummaryLabel => "Resumo",
        T::SummaryDescription => "Última rodada e erros registrados",
        T::SummaryEmpty => "Ainda não há resumo de rodada.",
        T::VerifyScope => "Quais cópias locais você quer validar?",
        T::VerifyGlobal => "Todas as cópias",
        T::VerifySelected => "Períodos configurados",
        T::VerifyCancel => "Cancelar",
        T::InventoryScope => "Quais meses você quer verificar?",
        T::RetryFilesAt => "Próxima tentativa dos arquivos:",
        T::AuditCounts => "Aprovados: {ok}; ausentes: {missing}; outras falhas: {bad}",
        T::RoundStageSummary => "Inventariados: {listed}\nCópias válidas registradas no período: {valid}\nBaixados: {downloaded}\nValidados agora: {copied}\nFalhos: {failed} · Adiados: {deferred}\nPendentes: {pending}\nPróxima checagem: {next}",
        T::LibTabVerificarOtra => "Verificar pasta…",
        T::LibTabBorrados => "Registro de exclusões",
        T::LibTabHistorial => "Exclusões recentes (restauráveis em 30 dias)",
        T::LibTabRestaurar => "Restaurar",
        T::LibTabRestaurarConf => "Confirmar?",
        T::LibTabCuenta => "Conta ativa: {c}",
        T::LibTabProtegidos => "{n} protegidos ({b})",
        T::LibTabMetaRapida => "Meta rápida:",
        T::LibTabMetaMayor => "Maiores",
        T::LibTabMetaAntiguo => "Antigos",
        T::LibTabSinElegibles => "Sem itens",
        T::LibTabVerProgreso => "Ver progresso…",
        T::LibTabAbrirIcloud => "iCloud Fotos ↗",
        T::AsModoMeta => "Liberar uma quantidade alvo",
        T::AsOrdenAntiguos => "Antigos",
        T::AsOrdenMayores => "Maiores",
        T::AsFiltroTodo => "Tudo",
        T::AsFiltroVideos => "Vídeos",
        T::AsFiltroFotos => "Fotos",
        T::AsMarcarTodos => "Todos",
        T::AsLimpiarSel => "Limpar",
        T::AsManteniendo => "Liberando em {s} s…",
        T::AsSeg1 => "Cópia verificada neste PC: seus arquivos locais nunca são apagados",
        T::AsSeg2 => "Movidos para “Apagados” no iCloud por 30 dias",
        T::AsSeg3 => "Últimos 30 dias e Fototeca Compartilhada sempre protegidos",
        T::AjustesTitulo => "Configurações",
        T::AjustesSub => "Clique em um valor para mudar a opção.",
        T::AjustesAutoCheck => "Buscar novidades no iCloud",
        T::AjustesAuto => "Automático",
        T::AjustesManual => "Manual",
        T::AjustesIntervalo => "Intervalo de verificação",
        T::AjustesAutoSave => "Baixar novos arquivos",
        T::AjustesAutoSaveOn => "Automático",
        T::AjustesAutoSaveOff => "Somente manual",
        T::AjustesConcurrencia => "Arquivos baixados por vez",
        T::AjustesAlcance => "O que salvar neste PC",
        T::AjustesTodo => "Salvar tudo",
        T::AjustesPeriodos => "Períodos",
        T::AjustesPeriodosPlaceholder => "Ex: 2026, 2025-11, 2025-12 ou 2024-01..2024-06",
        T::AjustesPeriodosOk => "{n} mês(es) selecionados para salvar localmente",
        T::AjustesRapidoEsteAnio => "+ Este ano",
        T::AjustesRapidoAnioAnt => "+ Ano ant.",
        T::AjustesRapido3Meses => "+ 3 meses",
        T::AjustesRapidoLimpiar => "Limpar",
        T::AjustesPeriodosSinCheck => "Verifique a conta para listar os anos e meses disponíveis no iCloud.",
        T::AjustesBotComprobar => "Verificar iCloud",
        T::AjustesPeriodosDisponibles => "Períodos detectados (clique no ano para marcar, › para meses):",
        T::AjustesPeriodosMesesDe => "Meses disponíveis em {y}:",
        T::AjustesFiltroMedia => "Tipo de mídia",
        T::AjustesMediaTodos => "Tudo",
        T::AjustesMediaFotos => "Só fotos",
        T::AjustesMediaVideos => "Só vídeos",
        T::AjustesMediaSinLive => "Sem Live MOV",
        T::AjustesReservaDisco => "Reserva mínima de disco",
        T::AjustesHorasSilencio => "Horário silencioso",
        T::AjustesVerifPeriodica => "Verificação periódica",
        T::AjustesAlertaLiberar => "Alerta de espaço liberável",
        T::AjustesNotificaciones => "Notificações",
        T::AjustesNotifTodas => "Todas",
        T::AjustesNotifErrores => "Só erros",
        T::AjustesNotifNo => "Desligadas",
        T::AjustesServidor => "Servidor iCloud",
        T::AjustesIdioma => "Idioma",
        T::AjustesIdiomaAuto => "Automático",
        T::AjustesInicioWin => "Iniciar com o Windows",
        T::AjustesActAuto => "Atualizações automáticas",
        T::AjustesSi => "Ativado",
        T::AjustesNo => "Desativado",
        T::BotGuardarAjustes => "Salvar e aplicar",
        T::BotAjustesGuardados => "Salvo!",
        T::BotRestablecer => "Restaurar padrões",
        T::LogsTitulo => "Logs de processos",
        T::LogsFuenteApp => "App",
        T::LogsFuentePuente => "iCloud",
        T::LogsVacio => "Ainda não há logs registrados.",
        T::LogsSinArchivo => "Sem arquivo de log ainda",
        T::BotActualizar => "Atualizar",
        T::BotCopiarLogs => "Copiar",
        T::BotLogsCopiados => "Copiado!",
        T::BotExportarDiag => "Exportar .zip",
        T::BotDiagExportado => "Exportado!",
        T::BotLimpiarLogs => "Limpar",
        T::AyudaDesc => "O iCopy salva e verifica os originais, Live Photos e edições no seu computador. Use o botão abaixo para abrir as fotos por conta, ano e mês.",
        T::AyudaPaso1 => "Escolha a pasta de destino e entre no iCloud. Aqui você também pode trocar de conta.",
        T::AyudaPaso2 => "Inicie ou pause a cópia e acompanhe o progresso. Fechar a janela mantém a cópia em andamento.",
        T::AyudaPaso3 => "Escolha o que baixar e se a cópia começa automaticamente ou quando você decidir.",
        T::AyudaPaso4 => "Revise os itens verificados antes de confirmar a exclusão do iCloud. Os últimos 30 dias ficam protegidos.",
        T::AyudaAdp => "Usa Proteção Avançada de Dados? Ative o acesso aos dados do iCloud pela web no iPhone.",
        T::AyudaTitulo => "Guia do iCopy",
        T::AyudaComoTitulo => "Onde fazer cada tarefa",
        T::CopiaModoAuto => "Auto · a cada {h} h",
        T::CopiaModoManual => "Verificação manual",
        T::CopiaModoSoloListar => "Só listar",
        T::CopiaAlcanceTodo => "Biblioteca completa",
        T::CopiaAlcancePeriodos => "Períodos: {p}",
        T::CopiaCarpeta => "Salvando em",
        T::CopiaAbrir => "Abrir ↗",
        T::CuentasSyncTodasDesc => "Sincroniza automaticamente todas as contas salvas em cada rodada",
        T::CuentasSecLista => "Suas contas salvas",
        T::LibSecResumen => "Visão geral do seu espaço no iCloud",
        T::LibSecModos => "Escolha como quer liberar espaço",
        T::AjustesSecSync => "Modo de uso e sincronização",
        T::AjustesSecAlcance => "O que salvar neste PC",
        T::AjustesSecAlmacen => "Conteúdo, disco e proteção",
        T::AjustesSecApp => "Aplicativo, avisos e idioma",
        T::AjustesTodoSub => "Salva toda a sua biblioteca (recomendado)",
        T::AjustesPeriodosSub => "Escolha apenas certos anos ou meses",
        T::AjustesDescAutoCheck => "Busca fotos novas em 2º plano ou só quando você clicar em Verificar",
        T::AjustesDescIntervalo => "De quanto em quanto tempo procura fotos novas no iCloud",
        T::AjustesDescIntervaloOff => "Inativo enquanto a busca estiver no modo Manual",
        T::AjustesDescAutoSave => "Baixa automaticamente ou apenas lista o que há no iCloud",
        T::AjustesDescConcurrencia => "Mais conexões aceleram o download em conexões rápidas",
        T::AjustesDescFiltroMedia => "Salve tudo, só fotos/vídeos ou ignore o vídeo curto de Live Photos",
        T::AjustesDescReservaDisco => "Pausa o backup automaticamente antes de lotar seu disco",
        T::AjustesDescHorasSilencio => "Pausa os backups automáticos durante essa faixa de horário",
        T::AjustesDescVerifPeriodica => "Confere periodicamente se seus arquivos locais seguem intactos",
        T::AjustesDescAlertaLiberar => "Avisa quando houver espaço verificado pronto para liberar no iCloud",
        T::AjustesDescNotif => "Escolha quais notificações do Windows você deseja receber",
        T::AjustesDescServidor => "Use icloud.com (global) ou icloud.com.cn (contas da China continental)",
        T::AjustesDescIdioma => "Altera o idioma exibido em todo o aplicativo",
        T::AjustesDescInicioWin => "Inicia o iCopy na bandeja automaticamente ao ligar o Windows",
        T::AjustesDescActAuto => "Baixa e instala atualizações assinadas quando não houver cópia ativa",
        T::AjustesSinGuardar => "Alterações não salvas",
        T::LogsSubApp => "Atividade do motor de cópia, verificação e liberação",
        T::LogsSubPuente => "Comunicação direta com os servidores da Apple iCloud",
        T::LogsLineas => "{n} linhas",
        T::AyudaIr => "Abrir →",
        T::AsFiltroEtq => "Incluir:",
        T::AsVerBorrados => "Registro de exclusões",
        T::LibPaso1 => "Escolha um modo",
        T::LibPaso2 => "Revise os arquivos",
        T::LibPaso3 => "Segure 2 s p/ confirmar",
        T::LibMetaTit => "Liberar uma quantidade rápida",
        T::LibMetaSub => "Seleciona automaticamente itens verificados até atingir a meta",
        T::LibElegirPill => "Escolher ›",
        T::LibVerificadosPill => "{n} verificados no PC",
        T::LibSecHistorial => "Histórico e recuperação (30 dias no iCloud)",
        T::AsModoDiasSub => "Apaga do iCloud apenas o que for mais antigo que o período mantido",
        T::AsModoMetaSub => "Ideal quando você só precisa recuperar alguns GB na conta",
        T::AsModoAniosSub => "Marque exatamente quais anos ou meses deseja apagar ou proteger",
        T::AsHintBorrar => "Os períodos marcados serão liberados do iCloud (últimos 30 dias protegidos).",
        T::AsHintConservar => "Os períodos marcados ficarão protegidos no iCloud; o restante será liberado.",
        T::NavSecPrincipal => "MENU",
        T::NavSecSistema => "SISTEMA",
        T::DashTitulo => "Painel principal",
        T::DashKpiProgreso => "Status do backup",
        T::DashKpiActividad => "Atividade",
        T::DashKpiLiberar => "Pronto p/ liberar",
        T::DashKpiAbrir => "Ver opções ↗",
        T::LogNoGuardada => "Não foi possível salvar a configuração: {e}",
        T::MenuAbrirApp => "Abrir iCopy",
        T::MenuCopiar => "Copiar agora",
        T::MenuPausar => "Pausar",
        T::MenuReanudar => "Retomar",
        T::MenuVerificar => "Verificar tudo",
        T::MenuVerificarCarpeta => "Verificar outra pasta…",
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
        _ => return None,
    })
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

textos! {
    // Panel: header and buttons
    IndVivo => "En vivo", "Live";
    IndAlDia => "Al día", "Up to date";
    IndEspera => "En espera", "Waiting";
    IndPausa => "En pausa", "Paused";
    IndSesion => "Inicia sesión", "Sign in";
    IndAtencion => "Atención", "Attention";
    IndError => "Error", "Error";
    BotPausar => "Pausar", "Pause";
    BotReanudar => "Reanudar", "Resume";
    BotRevisar => "Revisar ahora", "Check now";
    BotSesion => "Iniciar sesión", "Sign in";
    BotCarpeta => "Abrir carpeta", "Open folder";
    BotLiberar => "Liberar espacio", "Free up space";
    FilaAhora => "Ahora", "Now";
    FilaListado => "Último listado de iCloud", "Last iCloud scan";
    FilaErrores => "Errores", "Errors";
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
    TitRenovando => "Renovando enlaces de iCloud…", "Renewing iCloud links…";
    TitRevisando => "Revisando iCloud…", "Checking iCloud…";
    TitRenovandoN => "Renovando enlaces de iCloud… ({n} vistos)", "Renewing iCloud links… ({n} seen)";
    TitRevisandoN => "Revisando iCloud… ({n} vistos)", "Checking iCloud… ({n} seen)";
    TitCopiando1 => "Copiando {n} nuevo", "Copying {n} new item";
    TitCopiandoN => "Copiando {n} nuevos", "Copying {n} new items";
    TitVerificando => "Verificando tu copia", "Verifying your copy";
    TitAlDia => "Al día", "Up to date";
    TitVacio => "Aún no hay nada copiado", "Nothing copied yet";
    TitEspera => "En espera", "Waiting";
    TitPausa => "Copia en pausa", "Copy paused";
    TitSesion => "Tienes que iniciar sesión en iCloud", "You need to sign in to iCloud";
    TitSinEspacio => "No queda espacio en el disco", "The disk is full";
    TitSinDestino => "No encuentro la carpeta destino", "Can't find the destination folder";
    TitElige => "Elige una carpeta destino", "Choose a destination folder";
    TitFallo => "Algo ha fallado", "Something went wrong";
    UltimaRevision => "Última revisión {hace}", "Last check {hace}";
    ProximaMay => "Próxima en {d}", "Next in {d}";
    ProximaMin => "próxima en {d}", "next in {d}";
    NuncaRevisado => "Todavía no se ha revisado iCloud", "iCloud hasn't been checked yet";
    ListandoPrevisto => "{v} de ~{p}", "{v} of ~{p}";
    BuscandoNuevos => "Buscando fotos y vídeos nuevos", "Looking for new photos and videos";
    ArchivosDe => "{h} de {t} archivos", "{h} of {t} files";
    RevisadosDe => "{h} de {t} archivos revisados", "{h} of {t} files checked";
    Fototeca => "Fototeca: {v} de {t} archivos · {b}", "Library: {v} of {t} files · {b}";
    FototecaVacia => "Fototeca: aún vacía", "Library: still empty";
    AhoraRenovando => "Renovando enlaces de iCloud", "Renewing iCloud links";
    AhoraConsultando => "Consultando tu fototeca en iCloud", "Reading your iCloud library";
    AhoraPreparando => "Preparando la copia", "Preparing the copy";
    AhoraComprobando => "Comprobando los archivos copiados", "Checking the copied files";
    AhoraPrimera => "Esperando la primera revisión", "Waiting for the first check";
    AhoraNada => "Nada pendiente", "Nothing pending";
    Pendiente1 => "{n} archivo pendiente", "{n} file pending";
    PendientesN => "{n} archivos pendientes", "{n} files pending";
    AhoraSesion => "Esperando a que inicies sesión", "Waiting for you to sign in";
    AhoraEspacio => "Libera espacio en el disco destino", "Free up space on the destination disk";
    AhoraDisco => "Conecta el disco o elige otra carpeta", "Connect the disk or choose another folder";
    AhoraMenu => "Elige la carpeta en el menú del icono", "Choose the folder from the icon menu";
    AhoraReintento => "Se reintentará en la próxima ronda", "It will retry on the next round";
    EtqRitmo => "Ritmo", "Pace";
    EtqVelocidad => "Velocidad", "Speed";
    EtqMedia => "Velocidad media", "Average speed";
    Midiendo => "midiendo…", "measuring…";
    SinDescargasComprueba => "sin descargas (solo comprueba)", "no downloads (checking only)";
    UltimaRonda => "{v} (última ronda)", "{v} (last round)";
    SinDescargas => "sin descargas recientes", "no recent downloads";
    Nunca => "nunca", "never";
    // Panel: free up space
    LibTitulo => "Liberando espacio en iCloud", "Freeing up iCloud space";
    LibTituloHecho => "Espacio liberado en iCloud", "iCloud space freed up";
    LibTituloProblema => "No se terminó de liberar espacio", "Freeing up space didn't finish";
    LibTituloCancelado => "Liberación cancelada", "Freeing up space cancelled";
    LibConsultando => "Consultando iCloud…", "Checking iCloud…";
    LibComprobando => "Comprobando archivos en disco…", "Checking files on disk…";
    LibBorrando => "Borrando en iCloud…", "Deleting from iCloud…";
    LibPausa => "En pausa", "Paused";
    LibEsperaApple => "Apple pidió esperar · reanudando en {d}", "Apple asked to wait · resuming in {d}";
    LibEsperaAppleYa => "Apple pidió esperar · reanudando…", "Apple asked to wait · resuming…";
    LibEsperando => "Esperando tu confirmación…", "Waiting for your confirmation…";
    LibTerminado => "Terminado {hace}", "Finished {hace}";
    LibNoBorrados => " · {n} no se pudieron borrar", " · {n} couldn't be deleted";
    LibCancelada => "Cancelada {hace}", "Cancelled {hace}";
    LibFalloMotivo => "Falló {hace}: {e}", "Failed {hace}: {e}";
    LibFallo => "Falló {hace}", "Failed {hace}";
    LibDetenido => "Se detuvo {hace} sin terminar", "Stopped {hace} before finishing";
    LibListandoDe => "{v} de ~{t} elementos{eta}", "{v} of ~{t} items{eta}";
    LibVistos => "{n} elementos vistos", "{n} items seen";
    LibListos => "Listos para borrar: {n} elementos · {b}", "Ready to delete: {n} items · {b}";
    LibLiberados1 => "Liberados {b} ({n} elemento)", "Freed up {b} ({n} item)";
    LibLiberadosN => "Liberados {b} ({n} elementos)", "Freed up {b} ({n} items)";
    LibLiberadosParcial => "Liberados {b} ({h} de {t} elementos)", "Freed up {b} ({h} of {t} items)";
    LibBorradosDe => "Borrados {h} de {t} · {b}", "Deleted {h} of {t} · {b}";
    LibNadaBorrado => "No se borró nada de iCloud", "Nothing was deleted from iCloud";
    LibFallidosReintento => "{n} no se pudieron borrar · se reintentarán", "{n} couldn't be deleted · they'll be retried";
    LibVanAPapelera => "Van a «Eliminado recientemente» · el PC no se toca", "They go to “Recently Deleted” · your PC isn't touched";
    LibConserva => "Se conservan los últimos {d} días y la Fototeca Compartida", "Keeps the last {d} days and the Shared Library";
    LibConfirma => "Confirma para empezar a borrar", "Confirm to start deleting";
    LibVacia => "Vacía «Eliminado recientemente» para recuperarlo", "Empty “Recently Deleted” to get it back";
    LibReintentar => "Puedes volver a intentarlo desde el menú del icono", "You can try again from the icon menu";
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
    MenuVerificar => "Verificar todo", "Verify everything";
    MenuVerificarCarpeta => "Verificar otra carpeta…", "Verify another folder…";
    DlgVerificarCarpeta => "iCopy: elige la carpeta con las copias a verificar", "iCopy: choose the folder with copies to verify";
    MenuLiberar => "Liberar espacio en iCloud…", "Free up iCloud space…";
    MenuAbrir => "Abrir carpeta de fotos", "Open photos folder";
    MenuDestino => "Cambiar destino…", "Change destination…";
    MenuSesion => "Iniciar sesión en iCloud…", "Sign in to iCloud…";
    MenuAnadirCuenta => "Añadir otra cuenta de iCloud…", "Add another iCloud account…";
    MenuCerrarSesion => "Cerrar sesión de iCloud", "Sign out of iCloud";
    // Main window tabs, Accounts, Free up, Settings, Logs, and Help
    TabCopia => "Copia", "Backup";
    TabCuentas => "Cuentas", "Accounts";
    TabLiberar => "Liberar", "Free up";
    TabAjustes => "Ajustes", "Settings";
    TabLogs => "Logs", "Logs";
    TabAyuda => "Ayuda", "Help";
    LibTabTitulo => "Liberar espacio en iCloud", "Free up iCloud space";
    LibTabSub => "Libera espacio borrando de iCloud solo fotos ya copiadas y verificadas en este PC.", "Free up iCloud storage by deleting only photos already copied and verified on this PC.";
    LibTabListo => "Listo para liberar ahora", "Ready to free up now";
    LibTabListoCifras => "{n} elementos verificados · {b}", "{n} verified items · {b}";
    LibTabNada => "No hay archivos listos para liberar todavía (espera al primer backup o a que pasen 30 días).", "No files ready to free up yet (wait for backup to complete or 30 days to pass).";
    LibTabOptDescargado => "Todo lo descargado", "Everything downloaded";
    LibTabOptDescargadoSub => "Borra de iCloud todo lo verificado en este PC (conserva últimos 30 días)", "Delete all PC-verified items from iCloud (keeps last 30 days)";
    LibTabOptVideos => "Vídeos grandes primero", "Videos only (quick space)";
    LibTabOptVideosSub => "Libera solo vídeos ya verificados en este PC (recupera espacio rápido)", "Free only PC-verified videos from iCloud (reclaims space fast)";
    LibTabDesglose => "{p} fotos ({pb}) · {v} vídeos ({vb})", "{p} photos ({pb}) · {v} videos ({vb})";
    LibTabDiasRestantes => "Quedan {d}d", "{d}d left";
    LibTabVerifInline => "Verificando copia local: {p}% ({d} de {t})", "Verifying local copy: {p}% ({d} of {t})";
    AsLote => "Lote", "Batch";
    AsLoteVal => "{cur} de {tot}", "{cur} of {tot}";
    AsVelocidad => "Velocidad", "Speed";
    AsRestante => "Tiempo restante", "Time left";
    AsLiberadoHastaAhora => "Liberado hasta ahora", "Freed so far";
    AsApplePausaBanner => "Apple pidió una pausa temporal — reanudando automáticamente en {d}. Puedes continuar en segundo plano.", "Apple asked for a brief pause — resuming automatically in {d}. Safe to continue in background.";
    AsSegundoPlano => "Seguir en 2.º plano", "Continue in background";
    AsAbrirIcloud => "Abrir iCloud Fotos", "Open iCloud Photos";
    AsTopPeriodos => "Mayores periodos: {s}", "Largest periods: {s}";
    LibTabOptPeriodos => "Solo los periodos descargados", "Downloaded periods only";
    LibTabOptPeriodosSub => "Libera únicamente los periodos configurados en Ajustes ({p})", "Free only the periods configured in Settings ({p})";
    LibTabOpt6Meses => "Conservar últimos 6 meses", "Keep last 6 months";
    LibTabOpt6MesesSub => "Libera todo lo anterior a 6 meses que ya está verificado en el PC", "Free everything older than 6 months already verified on PC";
    LibTabOpt1Anio => "Conservar último año", "Keep last 1 year";
    LibTabOpt1AnioSub => "Libera todo lo anterior a 1 año que ya está verificado en el PC", "Free everything older than 1 year already verified on PC";
    LibTabOptPersonal => "Elegir años y meses…", "Choose years & months…";
    LibTabOptPersonalSub => "Elige manualmente qué años/meses borrar o conservar en iCloud", "Manually pick which years/months to delete or keep in iCloud";
    LibTabSeguridad => "Seguro: re-verifica en disco antes de borrar · nunca borra del PC · conserva últimos 30 días y Fototeca Compartida.", "Safe: re-verifies on disk first · never deletes from PC · always keeps last 30 days & Shared Library.";
    LibTabAbrirAsistente => "Abrir asistente…", "Open wizard…";
    LibTabVerificar => "Verificar copia", "Verify copy";
    VerifyScope => "¿Qué copias locales quieres validar?", "Which local copies should be validated?";
    VerifyGlobal => "Todas las copias", "All copies";
    VerifySelected => "Períodos configurados", "Configured periods";
    RetryFilesAt => "Reintento de archivos:", "File retry:";
    InventoryScope => "Selecciona los meses que deseas comprobar", "Select the months to check";
    AuditCounts => "Aprobados: {ok}; ausentes: {missing}; otros fallos: {bad}", "Passed: {ok}; missing: {missing}; other failures: {bad}";
    VerifyCancel => "Cancelar", "Cancel";
    SummaryLabel => "Resumen", "Summary";
    SummaryDescription => "Última ronda y errores registrados (se conserva al cerrar)", "Last round and recorded errors (kept after closing)";
    SummaryEmpty => "Todavía no hay un resumen de ronda.", "No round summary is available yet.";
    SummaryErrors => "Errores registrados recientes (hasta 20):", "Recent recorded errors (up to 20):";
    RoundStageSummary => "Inventariados: {listed}\nCopias válidas registradas en el ámbito: {valid}\nDescargados: {downloaded}\nValidados ahora: {copied}\nFallidos: {failed} · Aplazados: {deferred}\nPendientes: {pending}\nPróxima comprobación: {next}", "Inventoried: {listed}\nRecorded valid copies in scope: {valid}\nDownloaded: {downloaded}\nValidated now: {copied}\nFailed: {failed} · Deferred: {deferred}\nPending: {pending}\nNext check: {next}";
    LibTabVerificarOtra => "Verificar carpeta…", "Verify folder…";
    LibTabBorrados => "Registro de borrados", "Deletion log";
    LibTabHistorial => "Borrados recientes (restaurables 30 días)", "Recent deletions (restorable for 30 days)";
    LibTabRestaurar => "Restaurar", "Restore";
    LibTabRestaurarConf => "¿Confirmar?", "Confirm?";
    LibTabCuenta => "Cuenta activa: {c}", "Active account: {c}";
    LibTabProtegidos => "{n} protegidos ({b})", "{n} protected ({b})";
    LibTabMetaRapida => "Meta rápida:", "Quick goal:";
    LibTabMetaMayor => "Mayores", "Largest";
    LibTabMetaAntiguo => "Antiguos", "Oldest";
    LibTabSinElegibles => "Sin elementos", "None eligible";
    LibTabVerProgreso => "Ver progreso…", "View progress…";
    LibTabAbrirIcloud => "iCloud Fotos ↗", "iCloud Photos ↗";
    AsModoMeta => "Liberar una cantidad objetivo", "Free a target amount";
    AsOrdenAntiguos => "Antiguos", "Oldest";
    AsOrdenMayores => "Mayores", "Largest";
    AsFiltroTodo => "Todo", "All";
    AsFiltroVideos => "Vídeos", "Videos";
    AsFiltroFotos => "Fotos", "Photos";
    AsMarcarTodos => "Todos", "All";
    AsLimpiarSel => "Ninguno", "None";
    AsManteniendo => "Liberando en {s} s…", "Freeing in {s} s…";
    AsSeg1 => "Copia verificada en este PC: tus archivos locales nunca se borran", "Verified copy on this PC: your local files are never deleted";
    AsSeg2 => "Se mueven a «Eliminado recientemente» en iCloud durante 30 días", "Moved to “Recently Deleted” in iCloud for 30 days";
    AsSeg3 => "Últimos 30 días y Fototeca Compartida siempre protegidos", "Last 30 days and Shared Library are always protected";
    CuentasSyncTodas => "Sincronizar todas", "Sync all accounts";
    AjustesFiltroMedia => "Tipo de contenido", "Media filter";
    AjustesMediaTodos => "Todo", "All media";
    AjustesMediaFotos => "Solo fotos", "Photos only";
    AjustesMediaVideos => "Solo vídeos", "Videos only";
    AjustesMediaSinLive => "Sin Live MOV", "Skip Live MOV";
    AjustesReservaDisco => "Reserva mínima de disco", "Min free disk space";
    AjustesHorasSilencio => "Horario silencioso", "Quiet hours";
    AjustesVerifPeriodica => "Verificación periódica", "Scheduled verify";
    AjustesAlertaLiberar => "Aviso de espacio liberable", "Freeable space alert";
    AjustesNotificaciones => "Notificaciones", "Notifications";
    AjustesNotifTodas => "Todas", "All";
    AjustesNotifErrores => "Solo errores", "Errors only";
    AjustesNotifNo => "Desactivadas", "Off";
    AjustesServidor => "Servidor iCloud", "iCloud server";
    AjustesIdioma => "Idioma", "Language";
    AjustesIdiomaAuto => "Automático", "Auto";
    BotExportarDiag => "Exportar .zip", "Export .zip";
    BotDiagExportado => "Exportado", "Exported!";
    AvEspacioLiberable => "Tienes {b} ya verificados listos para liberar en iCloud.", "You have {b} verified and ready to free up in iCloud.";
    AjustesTitulo => "Configuración", "Settings";
    AjustesSub => "Haz clic en un valor para cambiar la opción.", "Click a value to change the setting.";
    AjustesAutoCheck => "Buscar novedades en iCloud", "Check for new items in iCloud";
    AjustesAuto => "Automático", "Automatic";
    AjustesManual => "Manual", "Manual only";
    AjustesIntervalo => "Intervalo de comprobación", "Check interval";
    AjustesAutoSave => "Descargar archivos nuevos", "Download new files";
    AjustesAutoSaveOn => "Automático", "Auto-save";
    AjustesAutoSaveOff => "Solo manual", "Manual copy";
    AjustesConcurrencia => "Archivos descargados a la vez", "Files downloaded at once";
    AjustesAlcance => "Qué guardar en este PC", "What to save locally";
    AjustesTodo => "Todo", "Save all";
    AjustesPeriodos => "Periodos", "Specific periods";
    AjustesPeriodosPlaceholder => "Ej: 2026, 2025-11, 2025-12 o 2024-01..2024-06", "e.g. 2026, 2025-11, 2025-12 or 2024-01..2024-06";
    AjustesPeriodosOk => "{n} mes(es) seleccionados para guardar localmente", "{n} month(s) selected to save locally";
    AjustesRapidoEsteAnio => "+ Este año", "+ This year";
    AjustesRapidoAnioAnt => "+ Año ant.", "+ Last year";
    AjustesRapido3Meses => "+ 3 meses", "+ Last 3 mo";
    AjustesRapidoLimpiar => "Limpiar", "Clear";
    AjustesPeriodosSinCheck => "Comprueba la cuenta para ver los años y meses disponibles en iCloud.", "Check your account to load available years and months from iCloud.";
    AjustesBotComprobar => "Comprobar iCloud", "Check iCloud";
    AjustesPeriodosDisponibles => "Periodos detectados (clic en el año para marcar, › para meses):", "Detected periods (click year to toggle, › for months):";
    AjustesPeriodosMesesDe => "Meses disponibles en {y}:", "Available months in {y}:";
    AjustesInicioWin => "Iniciar con Windows", "Start with Windows";
    AjustesActAuto => "Actualizaciones automáticas", "Automatic updates";
    AjustesSi => "Activado", "On";
    AjustesNo => "Desactivado", "Off";
    BotGuardarAjustes => "Guardar y aplicar", "Save & apply";
    BotAjustesGuardados => "Guardado", "Saved!";
    BotRestablecer => "Restablecer", "Reset defaults";
    LogsTitulo => "Logs de procesos", "Process logs";
    LogsFuenteApp => "App", "App";
    LogsFuentePuente => "iCloud", "iCloud";
    LogsVacio => "Todavía no hay logs registrados.", "No logs recorded yet.";
    LogsSinArchivo => "Sin archivo de log todavía", "No log file yet";
    BotActualizar => "Actualizar", "Refresh";
    BotCopiarLogs => "Copiar", "Copy";
    BotLogsCopiados => "Copiado", "Copied!";
    BotLimpiarLogs => "Limpiar", "Clear";
    CuentasTitulo => "Cuentas de iCloud", "iCloud accounts";
    CuentasSub => "Cada cuenta guarda sus fotos y registro en su propia carpeta.", "Each account stores its photos and registry in its own folder.";
    CuentasVacio => "No hay ninguna cuenta guardada. Pulsa «Añadir cuenta» para empezar.", "No saved accounts yet. Click “Add account” to get started.";
    CuentasActiva => "Activa", "Active";
    CuentasUsar => "Cambiar", "Switch";
    CuentasDestino => "Carpeta base", "Base folder";
    CuentasSinDestino => "Sin configurar", "Not configured";
    BotAnadirCuenta => "Añadir cuenta", "Add account";
    BotIniciarSesion => "Iniciar sesión", "Sign in";
    BotCerrarSesion => "Cerrar sesión", "Sign out";
    BotCambiarDestino => "Cambiar destino…", "Change folder…";
    AyudaTitulo => "Guía de iCopy", "iCopy guide";
    AyudaDesc => "iCopy guarda y verifica los originales, Live Photos y ediciones en tu equipo. Usa el botón de abajo para ver las fotos por cuenta, año y mes.", "iCopy saves and verifies originals, Live Photos and edits on your computer. Use the button below to browse photos by account, year and month.";
    AyudaComoTitulo => "Dónde hacer cada tarea", "Find the right tab";
    AyudaPaso1 => "Elige la carpeta de destino e inicia sesión en iCloud. También puedes cambiar de cuenta aquí.", "Choose a destination and sign in to iCloud. You can also switch accounts here.";
    AyudaPaso2 => "Inicia o pausa la copia y consulta el progreso. La copia continúa al cerrar la ventana.", "Start or pause a backup and check progress. Closing the window lets the backup continue.";
    AyudaPaso3 => "Elige qué descargar y si la copia empieza automáticamente o cuando tú decidas.", "Choose what to download and whether backups start automatically or manually.";
    AyudaPaso4 => "Revisa los elementos verificados antes de confirmar su borrado de iCloud. Se conservan los últimos 30 días.", "Review verified items before confirming removal from iCloud. The most recent 30 days are kept.";
    AyudaAdp => "¿Usas Protección avanzada de datos? Activa el acceso a los datos de iCloud en la web desde tu iPhone.", "Using Advanced Data Protection? Enable access to iCloud data on the web on your iPhone.";
    CopiaModoAuto => "Auto · cada {h} h", "Auto · every {h} h";
    CopiaModoManual => "Revisión manual", "Manual check";
    CopiaModoSoloListar => "Solo listar", "Scan only";
    CopiaAlcanceTodo => "Toda la fototeca", "Full library";
    CopiaAlcancePeriodos => "Periodos: {p}", "Periods: {p}";
    CopiaCarpeta => "Guardando en", "Saving to";
    CopiaAbrir => "Abrir ↗", "Open ↗";
    CuentasSyncTodasDesc => "Sincroniza automáticamente todas las cuentas guardadas en cada ronda", "Automatically back up all saved accounts on every round";
    CuentasSecLista => "Tus cuentas guardadas", "Your saved accounts";
    LibSecResumen => "Estado de tu espacio en iCloud", "Your iCloud storage overview";
    LibSecModos => "Elige cómo quieres liberar espacio", "Choose how you want to free up space";
    AjustesSecSync => "Modo de uso y sincronización", "Sync mode & automation";
    AjustesSecAlcance => "Alcance de la copia en este PC", "What to back up on this PC";
    AjustesSecAlmacen => "Contenido, disco y protección", "Content, storage & protection";
    AjustesSecApp => "Aplicación, avisos e idioma", "App, notifications & language";
    AjustesTodoSub => "Copia toda tu fototeca (recomendado)", "Back up your entire library (recommended)";
    AjustesPeriodosSub => "Elige solo ciertos años o meses", "Pick specific years or months only";
    AjustesDescAutoCheck => "Busca fotos nuevas en segundo plano o solo al pulsar Revisar", "Check iCloud automatically in background or only when you click Check";
    AjustesDescIntervalo => "Cada cuánto tiempo revisa si hay fotos nuevas en iCloud", "How often iCopy checks iCloud for new photos";
    AjustesDescIntervaloOff => "Desactivado mientras la búsqueda esté en modo Manual", "Inactive while check mode is set to Manual";
    AjustesDescAutoSave => "Descarga al instante o solo lista qué hay disponible", "Download new items right away or only scan what's available";
    AjustesDescConcurrencia => "Más conexiones aceleran la copia en redes rápidas", "More parallel connections speed up downloads on fast networks";
    AjustesDescFiltroMedia => "Elige si guardar fotos, vídeos o ignorar el clip MOV de Live Photos", "Save everything, photos/videos only, or skip Live Photo video clips";
    AjustesDescReservaDisco => "Pausa la copia automáticamente antes de llenar tu disco", "Automatically pause backup before your drive runs out of space";
    AjustesDescHorasSilencio => "Pausa las copias automáticas durante este horario", "Pause automatic background backups during these hours";
    AjustesDescVerifPeriodica => "Comprueba periódicamente que tus copias siguen intactas", "Periodically re-verify that your local files remain intact";
    AjustesDescAlertaLiberar => "Te avisa cuando tengas suficiente copia verificada para liberar", "Notify you when enough verified files are ready to free from iCloud";
    AjustesDescNotif => "Qué avisos emergentes de Windows quieres recibir", "Choose which Windows toast notifications you want to see";
    AjustesDescServidor => "Usa icloud.com (global) o icloud.com.cn (cuentas de China continental)", "Use icloud.com (global) or icloud.com.cn (mainland China accounts)";
    AjustesDescIdioma => "Cambia el idioma de toda la aplicación", "Change the display language across the app";
    AjustesDescInicioWin => "Abre iCopy en la bandeja automáticamente al encender el PC", "Start iCopy minimized in the system tray when Windows signs in";
    AjustesDescActAuto => "Descarga e instala mejoras firmadas cuando no haya copia activa", "Download and install signed updates when no backup is running";
    AjustesSinGuardar => "Cambios sin guardar", "Unsaved changes";
    LogsSubApp => "Actividad del motor de copia, verificación y liberación", "Backup engine, verification, and space-release activity";
    LogsSubPuente => "Comunicación directa con los servidores de Apple iCloud", "Direct communication with Apple iCloud servers";
    LogsLineas => "{n} líneas", "{n} lines";
    AyudaIr => "Ir →", "Open →";
    AsFiltroEtq => "Incluir:", "Include:";
    LibPaso1 => "Elige un modo", "Pick a mode";
    LibPaso2 => "Revisa los archivos", "Review files";
    LibPaso3 => "Confirma 2 s", "Hold 2 s to confirm";
    LibMetaTit => "Liberar una cantidad rápida", "Free a quick amount";
    LibMetaSub => "Selecciona automáticamente archivos verificados hasta alcanzar tu meta", "Automatically picks verified files up to your space goal";
    LibElegirPill => "Elegir ›", "Choose ›";
    LibVerificadosPill => "{n} verificados en PC", "{n} verified on PC";
    LibSecHistorial => "Historial y recuperación (30 días en iCloud)", "History & recovery (30 days in iCloud)";
    AsModoDiasSub => "Borra de iCloud solo lo más antiguo que el tiempo que elijas conservar", "Deletes from iCloud only items older than the window you keep";
    AsModoMetaSub => "Ideal cuando solo necesitas recuperar unos cuantos GB en tu cuenta", "Ideal when you just need to reclaim a few GB in your account";
    AsModoAniosSub => "Marca exactamente qué años o meses quieres borrar o proteger", "Check the exact years or months you want to delete or protect";
    AsHintBorrar => "Los periodos marcados se liberarán de iCloud (últimos 30 días protegidos).", "Checked periods will be freed from iCloud (last 30 days protected).";
    AsHintConservar => "Los periodos marcados quedarán protegidos en iCloud; se liberará el resto.", "Checked periods stay protected in iCloud; the rest will be freed.";
    NavSecPrincipal => "MENÚ", "MENU";
    NavSecSistema => "GENERAL", "GENERAL";
    DashTitulo => "Panel principal", "Dashboard";
    DashKpiProgreso => "Estado de la copia", "Backup status";
    DashKpiActividad => "Actividad", "Activity";
    DashKpiLiberar => "Listo para liberar", "Ready to free up";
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
    AvCopiados => "{n} archivos nuevos copiados y verificados", "{n} new files copied and verified";
    AvSesion => "La sesión de iCloud caducó. Menú del icono → Iniciar sesión en iCloud…", "Your iCloud session expired. Icon menu → Sign in to iCloud…";
    AvSinEspacio => "No queda espacio en {d}", "No space left on {d}";
    AvCopiaEnMarcha => "Hay una copia en marcha; vuelve a intentarlo luego.", "A copy is running; try again later.";
    AvVerificado => "Verificación completa: {n} archivos en perfecto estado", "Verification complete: {n} files in perfect condition";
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
    AsElegirSub => "Elige qué borrar de iCloud. Solo se borra lo que ya está copiado y verificado en tu PC.", "Choose what to delete from iCloud. Only what's already copied and verified on your PC is deleted.";
    AsModoDias => "Conservar en iCloud lo más reciente", "Keep the most recent in iCloud";
    AsModoAnios => "Por años y meses", "By years and months";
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
    AsSinInventario => "Aún no hay un listado de iCloud. Espera a que termine la primera copia.", "There's no iCloud scan yet. Wait for the first copy to finish.";
    AsSeLiberaran => "Se liberarán ~{n} elementos · {b}", "~{n} items will be freed up · {b}";
    AsNadaSeleccionado => "Con esta selección no se libera nada", "Nothing is freed up with this selection";
    AsRango => "De {desde} a {hasta}", "From {desde} to {hasta}";
    AsNoSeTocan => "No se tocan:", "Left untouched:";
    AsTodoCopiado => "Todo lo del rango elegido está copiado y verificado en tu PC", "Everything in the chosen range is copied and verified on your PC";
    AsExclNoCopiados => "{n} sin copiar aún", "{n} not copied yet";
    AsExclCompartida => "{n} de la Fototeca Compartida", "{n} in the Shared Library";
    AsExclNoLiberables => "{n} que icopia aún no sabe copiar", "{n} icopia can't copy yet";
    AsExclRecientes => "{n} añadidos hace menos de 30 días", "{n} added less than 30 days ago";
    AsAtipicos => "{n} con estructura atípica confirmada (se liberan)", "{n} with a confirmed unusual structure (freed up)";
    AsCancelar => "Cancelar", "Cancel";
    AsRevisarBtn => "Revisar", "Review";
    AsAtras => "Atrás", "Back";
    AsContinuar => "Continuar", "Continue";
    AsRevisandoTit => "Comprobando con iCloud y con tus archivos", "Checking with iCloud and your files";
    AsRevisandoSub => "Se vuelve a listar iCloud y se re-verifica en disco cada archivo antes de proponer nada.", "iCloud is listed again and every file is re-verified on disk before anything is proposed.";
    AsListoTit => "Listo para liberar", "Ready to free up";
    AsListoLinea => "{n} elementos · {b}", "{n} items · {b}";
    AsReverificados => "Re-verificados en disco: los {n} coinciden byte a byte con lo copiado", "Re-verified on disk: all {n} match the copy byte for byte";
    AsExcluidosReverif => "{n} excluidos por fallar la re-verificación (se volverán a copiar)", "{n} excluded for failing re-verification (they'll be copied again)";
    AsNadaQueLiberar => "Nada que liberar con este criterio", "Nothing to free up with this choice";
    AsVerLista => "Ver lista", "View list";
    AsAbrirCarpetas => "Abrir carpeta", "Open folder";
    AsRevisionFallo => "No se pudo revisar: {e}", "Couldn't review: {e}";
    AsConfirmarTit => "Confirma para liberar {b}", "Confirm to free up {b}";
    AsConfirmarTexto => "Se moverán {n} elementos de iCloud a «Eliminado recientemente», también en tu iPhone y tus otros dispositivos. Tus archivos del PC no se tocan.", "{n} items will be moved from iCloud to “Recently Deleted”, also on your iPhone and other devices. The files on your PC aren't touched.";
    AsEntiendo => "Entiendo que se moverán a «Eliminado recientemente» y que tengo 30 días para recuperarlas", "I understand they'll be moved to “Recently Deleted” and that I have 30 days to recover them";
    AsMantener => "Liberar {b}", "Free up {b}";
    AsMantenerAyuda => "Mantén pulsado 2 s (o la barra espaciadora)", "Press and hold for 2 s (or the space bar)";
    AsMantenerMarca => "Marca la casilla para poder liberar", "Tick the box to be able to free up";
    AsEnMarchaTit => "Liberando espacio en iCloud", "Freeing up iCloud space";
    AsEnMarchaSub => "Puedes cerrar esta ventana: el borrado sigue y lo verás en el panel del icono.", "You can close this window: deletion continues and you'll see it in the icon panel.";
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
    AsVerBorrados => "Registro de borrados", "Deletion log";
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
