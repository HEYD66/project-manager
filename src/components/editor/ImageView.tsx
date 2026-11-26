// 图片预览：适应窗口 / 实际大小 / 缩放（Ctrl+滚轮），棋盘格背景显示透明区域。
import { App, Button, Empty, Segmented, Space, Spin, Tooltip, Typography } from "antd";
import { MinusOutlined, PlusOutlined } from "@ant-design/icons";
import { useEffect, useRef, useState } from "react";
import { api, errText } from "../../api";
import { humanSize } from "../../lib/format";
import type { OpenFile } from "./EditorStore";

type Fit = "fit" | "actual";

export function ImageView({ file }: { file: OpenFile }) {
  const { message } = App.useApp();
  const [src, setSrc] = useState<string | null>(null);
  const [size, setSize] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [dims, setDims] = useState<{ w: number; h: number } | null>(null);
  const [fit, setFit] = useState<Fit>("fit");
  const [zoom, setZoom] = useState(1);
  const [bg, setBg] = useState<"check" | "light" | "dark">("check");
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let alive = true;
    setSrc(null);
    setError(null);
    setDims(null);
    api
      .editorImage(file.projectId, file.rel)
      .then((r) => {
        if (!alive) return;
        setSrc(`data:${r.mime};base64,${r.data}`);
        setSize(r.size);
      })
      .catch((e) => alive && setError(errText(e)));
    return () => {
      alive = false;
    };
  }, [file.projectId, file.rel, file.rev]);

  // 适应窗口时的缩放比例（不放大小图）
  const [boxSize, setBoxSize] = useState({ w: 0, h: 0 });
  useEffect(() => {
    if (!box.current) return;
    const ro = new ResizeObserver(([e]) => setBoxSize({ w: e.contentRect.width, h: e.contentRect.height }));
    ro.observe(box.current);
    return () => ro.disconnect();
  }, []);
  const fitScale = dims && boxSize.w ? Math.min(1, (boxSize.w - 32) / dims.w, (boxSize.h - 32) / dims.h) : 1;
  const scale = fit === "fit" ? fitScale : zoom;

  const setScale = (s: number) => {
    setFit("actual");
    setZoom(Math.min(32, Math.max(0.05, s)));
  };

  if (error) {
    const tooLarge = error.startsWith("TOO_LARGE:");
    return (
      <div className="image-view">
        <Empty
          style={{ marginTop: 100 }}
          description={tooLarge ? `图片有 ${humanSize(Number(error.slice(10)))}，超过 50 MB，无法在这里预览` : `无法显示这张图片：${error}`}
        >
          <Button onClick={() => api.openEntry(file.projectId, file.rel).catch((e) => message.error(errText(e)))}>用系统默认程序打开</Button>
        </Empty>
      </div>
    );
  }

  return (
    <div className="image-view">
      <div className="image-toolbar">
        <Space size="small">
          <Segmented
            size="small"
            value={fit === "fit" ? "fit" : "actual"}
            onChange={(v) => {
              setFit(v as Fit);
              if (v === "actual") setZoom(1);
            }}
            options={[
              { value: "fit", label: "适应窗口" },
              { value: "actual", label: "实际大小" },
            ]}
          />
          <Button size="small" icon={<MinusOutlined />} onClick={() => setScale(scale / 1.25)} />
          <Typography.Text style={{ width: 48, display: "inline-block", textAlign: "center" }}>{Math.round(scale * 100)}%</Typography.Text>
          <Button size="small" icon={<PlusOutlined />} onClick={() => setScale(scale * 1.25)} />
        </Space>
        <Space size="small">
          <Tooltip title="背景">
            <Segmented
              size="small"
              value={bg}
              onChange={(v) => setBg(v as typeof bg)}
              options={[
                { value: "check", label: "透明格" },
                { value: "light", label: "白" },
                { value: "dark", label: "黑" },
              ]}
            />
          </Tooltip>
          <Typography.Text type="secondary">
            {dims ? `${dims.w} × ${dims.h}` : ""} {size ? `· ${humanSize(size)}` : ""}
          </Typography.Text>
        </Space>
      </div>
      <div
        ref={box}
        className={`image-stage image-bg-${bg}`}
        onWheel={(e) => {
          if (!e.ctrlKey) return;
          e.preventDefault();
          setScale(scale * (e.deltaY < 0 ? 1.1 : 1 / 1.1));
        }}
        onDoubleClick={() => (fit === "fit" ? (setFit("actual"), setZoom(1)) : setFit("fit"))}
      >
        {!src ? (
          <Spin style={{ marginTop: 100 }} />
        ) : (
          <img
            src={src}
            alt={file.rel}
            draggable={false}
            onLoad={(e) => setDims({ w: e.currentTarget.naturalWidth || 1, h: e.currentTarget.naturalHeight || 1 })}
            onError={() => setError("文件内容不是有效的图片")}
            style={dims ? { width: dims.w * scale, height: dims.h * scale } : { visibility: "hidden" }}
          />
        )}
      </div>
    </div>
  );
}
