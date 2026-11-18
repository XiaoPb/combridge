import { BrowserRouter, Routes, Route, useNavigate, useLocation } from 'react-router-dom';
import { ConfigProvider, Spin, Result, Button, message } from 'antd';
import zhCN from 'antd/locale/zh_CN';
import enUS from 'antd/locale/en_US';
import { lazy, Suspense, useEffect, useState, useCallback, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useTranslation } from 'react-i18next';
import { MainLayout, ErrorBoundary, UpdateModal, McpConfirmModal } from './components';
import { updateApi, type UpdateInfo } from './api/tauri';
import { useTheme } from './hooks';
import { useConfigStore } from './stores/configStore';
import { useMenuVisibilityStore } from './stores/menuVisibilityStore';
import { useNotificationStore } from './stores/notificationStore';
import { initAllEventListeners, cleanupAllEventListeners } from './services/eventListeners';
import MenuVisibilityConfigModal from './components/MenuVisibilityConfigModal';
import './styles/global.css';

import { buildThemeConfig } from './theme/tokens';

const HomePage = lazy(() => import('./pages/Home'));
const SerialPage = lazy(() => import('./pages/Serial'));
const BlePage = lazy(() => import('./pages/Ble'));
const DevicePage = lazy(() => import('./components/device/DevicePage'));
const ProtocolPage = lazy(() => import('./pages/Protocol'));
const DashboardPage = lazy(() => import('./pages/Dashboard'));
const SystemPage = lazy(() => import('./pages/System'));
const WaveformPage = lazy(() => import('./pages/Waveform'));
const Spo2RefPage = lazy(() => import('./pages/Spo2Ref'));
const OtaPage = lazy(() => import('./pages/Ota'));

const LOADING_TIMEOUT_MS = 30000;

/** 旧路由（/gh3036、/gh3220）重定向到统一设备页（计划 §5.4.2） */
function LegacyChipRedirect({ chip }: { chip: string }) {
  const navigate = useNavigate();
  useEffect(() => {
    navigate(`/device?chip=${chip}`, { replace: true });
  }, [chip, navigate]);
  return <PageLoader />;
}

/**
 * 随路由重置的 ErrorBoundary。
 * 原先 ErrorBoundary 挂在 Routes 外层且无 key，一页抛错后整站都停在错误页。
 */
function RouteScopedErrorBoundary({ children }: { children: React.ReactNode }) {
  const location = useLocation();
  return <ErrorBoundary resetKey={location.pathname}>{children}</ErrorBoundary>;
}

interface PageLoaderProps {
  onLoadTimeout?: () => void;
}

function PageLoader({ onLoadTimeout }: PageLoaderProps) {
  const { t } = useTranslation();
  const [isTimeout, setIsTimeout] = useState(false);

  useEffect(() => {
    const timer = setTimeout(() => {
      setIsTimeout(true);
      onLoadTimeout?.();
    }, LOADING_TIMEOUT_MS);

    return () => clearTimeout(timer);
  }, [onLoadTimeout]);

  if (isTimeout) {
    return (
      <div style={{ 
        display: 'flex', 
        alignItems: 'center', 
        justifyContent: 'center', 
        height: '100%',
        width: '100%' 
      }}>
        <Result
          status="warning"
          title={t('common:error.loadingTimeout')}
          subTitle={t('common:error.loadingTimeoutDesc')}
          extra={[
            <Button key="reload" type="primary" onClick={() => window.location.reload()}>
              {t('common:error.refreshPage')}
            </Button>,
          ]}
        />
      </div>
    );
  }

  return (
    <div style={{ 
      display: 'flex', 
      alignItems: 'center', 
      justifyContent: 'center', 
      height: '100%',
      width: '100%' 
    }}>
      <Spin size="large" />
    </div>
  );
}

function AppContent() {
  const { isDark } = useTheme();
  const { i18n } = useTranslation();
  const { loadMenuVisibility } = useMenuVisibilityStore();
  const [antdLocale, setAntdLocale] = useState(zhCN);
  const [menuConfigOpen, setMenuConfigOpen] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [updateModalOpen, setUpdateModalOpen] = useState(false);
  const updateCheckStarted = useRef(false);

  useEffect(() => {
    loadMenuVisibility();
  }, [loadMenuVisibility]);

  useEffect(() => {
    if (updateCheckStarted.current) return;
    updateCheckStarted.current = true;
    updateApi.check()
      .then((info) => {
        if (info) {
          setUpdateInfo(info);
          setUpdateModalOpen(true);
        }
      })
      .catch((error) => console.warn('[Update] startup check failed', error));
  }, []);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.ctrlKey && event.altKey && event.code === 'KeyM') {
        event.preventDefault();
        setMenuConfigOpen(true);
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => {
      window.removeEventListener('keydown', handleKeyDown);
    };
  }, []);

  useEffect(() => {
    const config = useConfigStore.getState().getConfig();
    const savedLanguage = config.language || 'zh-CN';
    if (i18n.language !== savedLanguage) {
      i18n.changeLanguage(savedLanguage);
    }
    setAntdLocale(savedLanguage === 'zh-CN' ? zhCN : enUS);
    // 屏幕阅读器按 <html lang> 选择发音；index.html 里是硬编码 "en"（计划 F9）
    document.documentElement.lang = savedLanguage;

    const unsubscribe = useConfigStore.subscribe((state) => {
      const newLang = state.settings.language || 'zh-CN';
      if (i18n.language !== newLang) {
        i18n.changeLanguage(newLang);
      }
      setAntdLocale(newLang === 'zh-CN' ? zhCN : enUS);
      document.documentElement.lang = newLang;
    });

    invoke('show_main_window').catch((err) => {
      console.error('Failed to show main window:', err);
    });

    return unsubscribe;
  }, [i18n]);

  useEffect(() => {
    const interval = setInterval(() => {
      const notifications = useNotificationStore.getState().consumeNotifications();
      for (const n of notifications) {
        message[n.type](n.content);
      }
    }, 100);
    return () => clearInterval(interval);
  }, []);

  useEffect(() => {
    initAllEventListeners().catch((err) => {
      console.error('Failed to initialize event listeners:', err);
    });
    return () => {
      cleanupAllEventListeners().catch((err) => {
        console.error('Failed to cleanup event listeners:', err);
      });
    };
  }, []);

  useEffect(() => {
    const hideSplashScreen = () => {
      const splash = document.getElementById('splash-screen');
      if (splash) {
        splash.classList.add('hidden');
        setTimeout(() => {
          splash.remove();
        }, 300);
      }
    };

    requestAnimationFrame(() => {
      setTimeout(hideSplashScreen, 100);
    });
  }, []);

  useEffect(() => {
    const isDev = import.meta.env.DEV;
    
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'F12' || (event.ctrlKey && event.shiftKey && event.key === 'I')) {
        event.preventDefault();
        if (isDev) {
          invoke('open_devtools').catch((err) => {
            console.error('Failed to open devtools:', err);
          });
        }
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => {
      window.removeEventListener('keydown', handleKeyDown);
    };
  }, []);

  useEffect(() => {
    const isDev = import.meta.env.DEV;
    
    const handleContextMenu = (event: MouseEvent) => {
      if (isDev) {
        event.preventDefault();
        invoke('open_devtools').catch((err) => {
          console.error('Failed to open devtools:', err);
        });
      } else {
        const target = event.target as HTMLElement;
        const isChartArea = target?.closest('.chart-container') !== null;
        if (!isChartArea) {
          event.preventDefault();
        }
      }
    };

    document.addEventListener('contextmenu', handleContextMenu);
    return () => {
      document.removeEventListener('contextmenu', handleContextMenu);
    };
  }, []);

  const handleLoadTimeout = useCallback(() => {
    console.error('Page loading timeout after 30 seconds');
  }, []);

  return (
    <ConfigProvider locale={antdLocale} theme={buildThemeConfig(isDark)}>
      <BrowserRouter>
        <MenuVisibilityConfigModal
          open={menuConfigOpen}
          onClose={() => setMenuConfigOpen(false)}
        />
        <UpdateModal
          update={updateInfo}
          open={updateModalOpen}
          onClose={() => setUpdateModalOpen(false)}
        />
        {/* MCP 危险操作确认：客户端不支持 elicitation 时由本机窗口兜底 */}
        <McpConfirmModal />
        <Routes>
          <Route
            path="/spo2-ref"
            element={
              <ErrorBoundary>
                <Suspense fallback={<PageLoader onLoadTimeout={handleLoadTimeout} />}>
                  <Spo2RefPage />
                </Suspense>
              </ErrorBoundary>
            }
          />
          <Route
            path="*"
            element={
              <MainLayout>
                <RouteScopedErrorBoundary>
                  <Suspense fallback={<PageLoader onLoadTimeout={handleLoadTimeout} />}>
                    <Routes>
                      <Route path="/" element={<HomePage />} />
                      <Route path="/serial" element={<SerialPage />} />
                      <Route path="/ble" element={<BlePage />} />
                      <Route path="/device" element={<DevicePage />} />
                      {/* 旧路径重定向：保证书签/文档链接不失效（计划 W1） */}
                      <Route path="/gh3036" element={<LegacyChipRedirect chip="gh3036" />} />
                      <Route path="/gh3220" element={<LegacyChipRedirect chip="gh3220" />} />
                      <Route path="/protocol" element={<ProtocolPage />} />
                      <Route path="/dashboard" element={<DashboardPage />} />
                      <Route path="/waveform" element={<WaveformPage />} />
                      <Route path="/system" element={<SystemPage />} />
                      <Route path="/ota" element={<OtaPage />} />
                    </Routes>
                  </Suspense>
                </RouteScopedErrorBoundary>
              </MainLayout>
            }
          />
        </Routes>
      </BrowserRouter>
    </ConfigProvider>
  );
}

function App() {
  return (
    <ErrorBoundary>
      <AppContent />
    </ErrorBoundary>
  );
}

export default App;


