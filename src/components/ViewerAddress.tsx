import { useEffect, useState } from "react";
import { invoke } from "../platform/bridge";

interface ViewerInfoDto {
  url: string | null;
  error: string | null;
}

export function ViewerAddress() {
  const [info, setInfo] = useState<ViewerInfoDto | null>(null);

  useEffect(() => {
    invoke<ViewerInfoDto>("get_viewer_info").then(setInfo).catch(console.error);
  }, []);

  return (
    <div className="setting-section">
      <div className="setting-label">iPad / 브라우저에서 보기</div>
      <div className="setting-path" style={{ fontSize: 13, userSelect: "text" }}>
        {info?.error
          ? `서버를 시작하지 못했습니다: ${info.error}`
          : info
            ? (info.url ?? "PC의 네트워크 주소를 찾지 못했습니다.")
            : "확인 중..."}
      </div>
      <div className="setting-hint">
        같은 공유기에 연결된 기기에서 이 주소를 열면 지도와 레이드 상태를 볼 수
        있습니다. 연결되지 않으면 Windows 방화벽에서 개인 네트워크를 허용해 주세요.
      </div>
    </div>
  );
}
