import { Component, ErrorInfo, ReactNode } from 'react';
import { Result, Button, Typography } from 'antd';
import { useTranslation } from 'react-i18next';

const { Paragraph, Text } = Typography;

interface ErrorBoundaryProps {
  children: ReactNode;
  fallback?: ReactNode;
  onReset?: () => void;
  /**
   * 重置标识（通常是路由 pathname）。
   * 值变化时自动清除错误态 —— 此前一页抛错后切到别的页仍停在错误页。
   */
  resetKey?: string;
}

interface ErrorBoundaryState {
  hasError: boolean;
  error: Error | null;
  errorInfo: ErrorInfo | null;
}

interface ErrorDisplayProps {
  error: Error | null;
  errorInfo: ErrorInfo | null;
  onReset: () => void;
}

function ErrorDisplay({ error, errorInfo, onReset }: ErrorDisplayProps) {
  const { t } = useTranslation();

  return (
    <div style={{ padding: 24 }}>
      <Result
        status="error"
        title={t('common:error.pageError')}
        subTitle={t('common:error.pageErrorDesc')}
        extra={[
          <Button key="reset" type="primary" onClick={onReset}>
            {t('common:error.retry')}
          </Button>,
          <Button key="reload" onClick={() => window.location.reload()}>
            {t('common:error.refreshPage')}
          </Button>,
        ]}
      >
        <div style={{ textAlign: 'left', maxWidth: 600, margin: '0 auto' }}>
          <Paragraph>
            <Text strong style={{ fontSize: 16 }}>
              {t('common:error.errorMessage')}:
            </Text>
          </Paragraph>
          <Paragraph>
            <Text code>{error?.message}</Text>
          </Paragraph>
          {errorInfo && (
            <>
              <Paragraph>
                <Text strong style={{ fontSize: 16 }}>
                  {t('common:error.componentStack')}:
                </Text>
              </Paragraph>
              <Paragraph>
                <pre
                  style={{
                    fontSize: 12,
                    overflow: 'auto',
                    maxHeight: 200,
                    // 原先硬编码 #f5f5f5 在深色模式是一块刺眼白底
                    backgroundColor: 'var(--bg-tertiary)',
                    color: 'var(--text-primary)',
                    padding: 12,
                    borderRadius: 4,
                  }}
                >
                  {errorInfo.componentStack}
                </pre>
              </Paragraph>
            </>
          )}
        </div>
      </Result>
    </div>
  );
}

class ErrorBoundary extends Component<ErrorBoundaryProps, ErrorBoundaryState> {
  constructor(props: ErrorBoundaryProps) {
    super(props);
    this.state = {
      hasError: false,
      error: null,
      errorInfo: null,
    };
  }

  static getDerivedStateFromError(error: Error): Partial<ErrorBoundaryState> {
    return { hasError: true, error };
  }

  componentDidCatch(error: Error, errorInfo: ErrorInfo): void {
    this.setState({ errorInfo });
    console.error('ErrorBoundary caught an error:', error, errorInfo);
  }

  componentDidUpdate(prevProps: ErrorBoundaryProps): void {
    // 路由变化 → 错误态自动清除，避免错误页「粘」在导航上
    if (
      this.state.hasError &&
      this.props.resetKey !== undefined &&
      prevProps.resetKey !== this.props.resetKey
    ) {
      this.setState({ hasError: false, error: null, errorInfo: null });
    }
  }

  handleReset = (): void => {
    this.setState({
      hasError: false,
      error: null,
      errorInfo: null,
    });
    if (this.props.onReset) {
      this.props.onReset();
    }
  };

  render(): ReactNode {
    if (this.state.hasError) {
      if (this.props.fallback) {
        return this.props.fallback;
      }

      return (
        <ErrorDisplay
          error={this.state.error}
          errorInfo={this.state.errorInfo}
          onReset={this.handleReset}
        />
      );
    }

    return this.props.children;
  }
}

export default ErrorBoundary;
