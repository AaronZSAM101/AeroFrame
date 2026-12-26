import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
} from 'react';
import { App as AntdApp, Modal } from 'antd';
import { useFullSizeSource } from '../../hooks/useFullSizeSource';
import { WorkspaceSwitch } from '../WorkspaceSwitch';
import { CullingApi } from '../../api/culling';
import { PhotosApi } from '../../api/photos';
import { SpotsApi } from '../../api/spots';
import { StageApi } from '../../api/stage';
import { useAppDispatch, useAppSelector } from '../../store';
import {
  setGpsCustomAircraftLength,
  setGpsSettings,
  setZoomMode,
} from '../../store/appSlice';
import {
  dropSpot,
  patchCull,
  patchPhotoExif,
  putSpot,
  setLens,
  setRegs,
  setStagedOps,
} from '../../store/photosSlice';
import type { CullTag, OpKind, Photo, Spot, ZoomMode } from '../../types';
import { errorText } from '../../utils/errors';
import {
  type GpsCoordMode,
  gpsMapData,
} from '../../utils/gps';
import { buildAreaPath, computeHistograms, peakOf } from '../../utils/histogram';
import { useDeferredPan, usePhotoPan } from '../../hooks/usePhotoPan';
import { imagePixels, previewSide, relativePoint } from '../../utils/viewer';
import { thumbUrl, viewerUrl, subpath } from '../../utils/paths';
import { folderSpot, gpsFromSpotExif, spotKey } from '../../utils/spot';
import { stagedSets } from '../../utils/staged';
import { GpsMapSection, type GpsMapState } from './GpsMapSection';
import { InfoPanel } from './InfoPanel';
import { MapSettingsModal } from './MapSettingsModal';
import { SpotEditorModal } from './SpotEditorModal';

const MIN_ZOOM = 0.05;
const MAX_ZOOM = 8;

interface ViewerProps {
  open: boolean;
  photos: Photo[];
  index: number | null;
  keysDisabled: boolean;
  mode?: 'photo' | 'cull';
  onClose: () => void;
  onNavigate: (index: number) => void;
  onOpenFileOp: (kind: OpKind, src: string) => void;
  onOpenExifEdit: (src: string) => void;
  onOpenStaged?: () => void;
}

function emptyMapState(sp: string): GpsMapState {
  return {
    subpath: sp,
    centerLat: null,
    centerLon: null,
    active: false,
    points: [],
    focalGuide: false,
  };
}

function clampZoom(scale: number): number {
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, scale));
}

export function Viewer({
  open,
  photos,
  index,
  keysDisabled,
  mode = 'photo',
  onClose,
  onNavigate,
  onOpenFileOp,
  onOpenExifEdit,
  onOpenStaged,
}: ViewerProps) {
  const dispatch = useAppDispatch();
  const { message } = AntdApp.useApp();
  const readOnly = useAppSelector((state) => state.app.readOnly);
  const exiftoolAvailable = useAppSelector((state) => state.app.exiftoolAvailable);
  const ocrAvailable = useAppSelector((state) => state.app.ocrAvailable);
  const zoomModePref = useAppSelector((state) => state.app.zoomMode);
  const gpsSettings = useAppSelector((state) => state.app.gpsSettings);
  const gpsCustomLength = useAppSelector((state) => state.app.gpsCustomAircraftLength);
  const stagedOps = useAppSelector((state) => state.photos.stagedOps);
  const spots = useAppSelector((state) => state.photos.spots);

  const currentPhoto = index != null ? photos[index] ?? null : null;
  const currentSp = currentPhoto ? subpath(currentPhoto) : '';
  const spotArchive = currentPhoto ? folderSpot(spots, currentPhoto.folder) : null;
  const staged = stagedSets(stagedOps);
  const isStaged = !!currentSp && staged.deletes.has(currentSp);

  const imgRef = useRef<HTMLImageElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const stageRef = useRef<HTMLDivElement | null>(null);
  const contentRef = useRef<HTMLDivElement | null>(null);
  const gridRef = useRef<SVGSVGElement | null>(null);
  const fineGridRef = useRef<HTMLDivElement | null>(null);
  const vinfoRef = useRef<HTMLDivElement | null>(null);

  const zoomModeRef = useRef<ZoomMode>(zoomModePref);
  const zoomScaleRef = useRef(1);
  const equalizeRef = useRef(false);
  const togglesRef = useRef({ rgbOn: false, histOn: false });
  const currentSpRef = useRef(currentSp);
  const prefetchedRef = useRef<Set<string>>(new Set());
  const cullSeqRef = useRef<Map<string, number>>(new Map());
  const cullConfirmedRef = useRef<Map<string, CullTag>>(new Map());
  const deleteBusy = useRef(false);
  const [filmHeight, setFilmHeight] = useState(() => {
    try {
      const saved = Number(localStorage.getItem('aeroframe.filmHeight'));
      if (saved >= 40 && saved <= 180) return saved;
    } catch { /* Storage is optional. */ }
    return 84;
  });
  const resizeStart = useRef<{ y: number; height: number } | null>(null);
  const updateHeight = (value: number) => {
    const height = Math.round(Math.max(40, Math.min(180, window.innerHeight * 0.3, value)));
    setFilmHeight(height);
    try { localStorage.setItem('aeroframe.filmHeight', String(height)); } catch { /* Session only. */ }
  };
  const deferred = useDeferredPan();
  const customWidth = useRef<{ key: string; width: number } | null>(null);
  const photoRef = useRef(currentPhoto);
  photoRef.current = currentPhoto;
  const [zoomPercent, setZoomPercent] = useState(100);

  const [equalizeOn, setEqualizeOn] = useState(false);
  const [gridOn, setGridOn] = useState(false);
  const [fineGridOn, setFineGridOn] = useState(false);
  const [rgbOn, setRgbOn] = useState(false);
  const [histOn, setHistOn] = useState(false);
  const [infoOn, setInfoOn] = useState(true);
  const [zoomMode, setZoomModeState] = useState<ZoomMode>(zoomModePref);
  const [spinner, setSpinner] = useState(false);
  const [rgbPaths, setRgbPaths] = useState<{ r: string; g: string; b: string } | null>(null);
  const [histPath, setHistPath] = useState('');
  const [mapState, setMapState] = useState<GpsMapState>(() => emptyMapState(''));
  const [coordModes, setCoordModes] = useState<Record<'lat' | 'lon', GpsCoordMode>>({
    lat: 'dms',
    lon: 'dms',
  });
  const [mapSettingsOpen, setMapSettingsOpen] = useState(false);
  const [largeMapOpen, setLargeMapOpen] = useState(false);
  const [regBusy, setRegBusy] = useState(false);
  const [regError, setRegError] = useState<string | null>(null);
  const [spotOpen, setSpotOpen] = useState(false);
  const [spotBusy, setSpotBusy] = useState(false);
  const [spotError, setSpotError] = useState<string | null>(null);
  const cullMode = mode === 'cull';
  const [side, setSide] = useState(() => previewSide(window.innerWidth, window.innerHeight, window.devicePixelRatio));
  const center = useRef({ x: 0.5, y: 0.5 });
  const correctedScroll = useRef({ x: 0, y: 0 });
  const lastIndex = useRef(index);
  const direction = useRef(1);
  const step = index != null && lastIndex.current != null && index !== lastIndex.current
    ? Math.sign(index - lastIndex.current) : direction.current;
  useEffect(() => {
    lastIndex.current = index;
    direction.current = step;
  }, [index, step]);
  const ahead = index == null ? undefined : photos[index + step];
  useEffect(() => {
    const stage = stageRef.current;
    if (!open || !stage) return;
    const measure = () => setSide(previewSide(stage.clientWidth, stage.clientHeight, window.devicePixelRatio));
    const observer = new ResizeObserver(measure);
    measure();
    observer.observe(stage);
    window.addEventListener('resize', measure);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', measure);
    };
  }, [open]);
  const fullSize = useFullSizeSource(
    currentPhoto,
    ahead,
    side,
    open && (zoomMode === 'actual' || zoomMode === 'custom'),
  );

  useEffect(() => {
    equalizeRef.current = false;
    setEqualizeOn(false);
  }, [fullSize.src]);

  currentSpRef.current = currentSp;

  useEffect(() => {
    zoomModeRef.current = zoomMode;
  }, [zoomMode]);

  useEffect(() => {
    togglesRef.current = { rgbOn, histOn };
  }, [rgbOn, histOn]);

  const displaySource = useCallback(
    (): HTMLImageElement | HTMLCanvasElement | null =>
      equalizeRef.current ? canvasRef.current : imgRef.current,
    [],
  );

  const fitGridToImage = useCallback(() => {
    const content = contentRef.current;
    const grid = gridRef.current;
    const fine = fineGridRef.current;
    if (!content || !grid || !fine) return;
    const rect = content.getBoundingClientRect();
    if (!rect.width || !rect.height) return;
    const fineX = Math.max(4, (rect.width * 25) / 1024);
    const fineY = Math.max(4, (rect.height * 25) / 683);
    const styles = { left: '0', top: '0', width: '100%', height: '100%' };
    Object.assign(grid.style, styles);
    Object.assign(fine.style, styles);
    fine.style.setProperty('--fine-grid-x', `${fineX}px`);
    fine.style.setProperty('--fine-grid-y', `${fineY}px`);
  }, []);

  const adjustVinfoHeight = useCallback(() => {
    const vinfo = vinfoRef.current;
    if (!vinfo) return;
    if (!window.matchMedia('(max-width: 900px) and (orientation: portrait)').matches) {
      vinfo.style.maxHeight = '';
      return;
    }
    const img = equalizeRef.current ? canvasRef.current : imgRef.current;
    if (!img) return;
    const rect = img.getBoundingClientRect();
    vinfo.style.maxHeight = `${Math.max(0, Math.floor(window.innerHeight - rect.bottom - 8))}px`;
  }, []);

  const applyZoom = useCallback(
    (options: {
      mode?: ZoomMode;
      scale?: number | null;
      anchor?: { x: number; y: number } | null;
      preserveCenter?: boolean;
    } = {}) => {
      const {
        mode = zoomModeRef.current,
        scale = null,
        anchor = null,
        preserveCenter = true,
      } = options;
      // Preserve the requested mode while the preview is still loading.
      zoomModeRef.current = mode;
      setZoomModeState(mode);
      const src = displaySource();
      const stage = stageRef.current;
      const content = contentRef.current;
      if (!src || !stage || !content) return;
      const image = src instanceof HTMLImageElement;
      const preview = image && src.getAttribute('src')?.includes('/preview/');
      const pixels = imagePixels(image ? src.naturalWidth : src.width, image ? src.naturalHeight : src.height,
        preview ? photoRef.current?.exif : undefined);
      const density = window.devicePixelRatio || 1;
      const width = pixels.width / density;
      const height = pixels.height / density;
      if (!width || !height) return;

      const stageW = Math.max(1, stage.clientWidth);
      const stageH = Math.max(1, stage.clientHeight);
      const key = currentSpRef.current;
      const unknown = preview && pixels.width === src.naturalWidth;
      if (mode !== 'actual' || deferred.current?.key !== key) deferred.current = null;
      if (mode !== 'custom' || customWidth.current?.key !== key) customWidth.current = null;
      if (mode === 'actual' && unknown) {
        deferred.current ??= { key, x: 0, y: 0 };
        const fit = Math.min(stageW / width, stageH / height);
        content.style.width = Math.round(width * fit) + 'px';
        content.style.height = Math.round(height * fit) + 'px';
        correctedScroll.current = { x: stage.scrollLeft, y: stage.scrollTop };
        zoomScaleRef.current = fit;
        return;
      }
      if (deferred.current) {
        center.current = {
          x: center.current.x + deferred.current.x / width,
          y: center.current.y + deferred.current.y / height,
        };
        deferred.current = null;
      }
      let nextScale: number;
      if (scale != null) {
        nextScale = clampZoom(scale);
      } else if (mode === 'fit') {
        nextScale = Math.min(stageW / width, stageH / height);
      } else if (mode === 'fill') {
        nextScale = Math.max(stageW / width, stageH / height);
      } else if (mode === 'custom') {
        nextScale = clampZoom(customWidth.current ? customWidth.current.width / width : zoomScaleRef.current);
      } else {
        nextScale = 1;
      }

      customWidth.current = mode === 'custom' && unknown ? { key, width: width * nextScale } : null;
      const anchorPoint = anchor || { x: stageW / 2, y: stageH / 2 };
      // Normalized coordinates survive preview → JPEG → RAW and different burst resolutions.
      const point = preserveCenter && anchor ? {
        x: relativePoint(stage.scrollLeft, anchor.x, stageW, content.offsetWidth),
        y: relativePoint(stage.scrollTop, anchor.y, stageH, content.offsetHeight),
      } : center.current;
      if (mode === 'fit' || mode === 'fill') center.current = { x: 0.5, y: 0.5 };
      const focus = mode === 'fit' || mode === 'fill' ? center.current : point;

      zoomModeRef.current = mode;
      zoomScaleRef.current = nextScale;
      if (mode === 'custom') setZoomPercent(Math.round(nextScale * 100));
      setZoomModeState(mode);

      content.style.width = `${Math.max(1, Math.round(width * nextScale))}px`;
      content.style.height = `${Math.max(1, Math.round(height * nextScale))}px`;

      stage.scrollLeft = focus.x * content.offsetWidth - anchorPoint.x;
      stage.scrollTop = focus.y * content.offsetHeight - anchorPoint.y;
      correctedScroll.current = { x: stage.scrollLeft, y: stage.scrollTop };
      if (anchor) {
        center.current = {
          x: relativePoint(stage.scrollLeft, stageW / 2, stageW, content.offsetWidth),
          y: relativePoint(stage.scrollTop, stageH / 2, stageH, content.offsetHeight),
        };
      }
      requestAnimationFrame(() => {
        fitGridToImage();
        adjustVinfoHeight();
      });
    },
    [displaySource, fitGridToImage, adjustVinfoHeight],
  );

  useLayoutEffect(() => {
    if (imgRef.current?.complete && imgRef.current.src.includes('/preview/')) applyZoom();
  }, [currentPhoto?.exif.image_width, currentPhoto?.exif.image_height, applyZoom]);

  const refreshHistograms = useCallback(() => {
    const { rgbOn: rgb, histOn: hist } = togglesRef.current;
    if (!rgb && !hist) return;
    const histograms = computeHistograms(displaySource());
    if (!histograms) return;
    if (rgb) {
      const peak = Math.max(
        peakOf(histograms.r),
        peakOf(histograms.g),
        peakOf(histograms.b),
      );
      setRgbPaths({
        r: buildAreaPath(histograms.r, 256, 100, peak),
        g: buildAreaPath(histograms.g, 256, 100, peak),
        b: buildAreaPath(histograms.b, 256, 100, peak),
      });
    }
    if (hist) {
      setHistPath(buildAreaPath(histograms.L, 256, 100, peakOf(histograms.L)));
    }
  }, [displaySource]);

  const aheadUrl = ahead ? viewerUrl(ahead, 1440) : '';
  useEffect(() => {
    if (!open || !aheadUrl || prefetchedRef.current.has(aheadUrl)) return;
    const timer = setTimeout(() => {
      const seen = prefetchedRef.current;
      seen.add(aheadUrl);
      if (seen.size > 80) seen.delete(seen.values().next().value!);
      const image = new Image();
      image.fetchPriority = 'low';
      image.onerror = () => { seen.delete(aheadUrl); };
      image.src = aheadUrl;
    }, 180);
    return () => clearTimeout(timer);
  }, [open, aheadUrl]);

  const rememberCenter = () => {
    const stage = stageRef.current;
    const content = contentRef.current;
    if (!stage || !content || deferred.current) return;
    if (stage.scrollLeft !== correctedScroll.current.x || stage.scrollTop !== correctedScroll.current.y) {
      center.current = {
        x: relativePoint(stage.scrollLeft, stage.clientWidth / 2, stage.clientWidth, content.offsetWidth),
        y: relativePoint(stage.scrollTop, stage.clientHeight / 2, stage.clientHeight, content.offsetHeight),
      };
      correctedScroll.current = { x: stage.scrollLeft, y: stage.scrollTop };
    }
    fitGridToImage();
  };

  const handleImageLoad = () => {
    if (imgRef.current) fullSize.previewLoaded(imgRef.current);
    setSpinner(false);
    applyZoom({ mode: zoomModeRef.current, preserveCenter: false });
    fitGridToImage();
    adjustVinfoHeight();
    refreshHistograms();
  };

  useEffect(() => {
    if (!open) return;
    equalizeRef.current = false;
    setEqualizeOn(false);
    setGridOn(false);
    setFineGridOn(false);
    setRgbOn(false);
    setHistOn(false);
    setInfoOn(true);
    center.current = { x: 0.5, y: 0.5 };
    zoomScaleRef.current = 1;
    setLargeMapOpen(false);
    setMapSettingsOpen(false);
  }, [open]);

  useEffect(() => {
    if (!open || !currentSp) return;
    setMapState((state) =>
      state.subpath === currentSp ? state : emptyMapState(currentSp),
    );
    equalizeRef.current = false;
    setEqualizeOn(false);
    setSpinner(true);
  }, [open, currentSp]);

  useEffect(() => {
    if (!open) return;
    const stage = stageRef.current;
    if (!stage) return;
    const zoomAt = (scale: number, x: number, y: number) => {
      const rect = stage.getBoundingClientRect();
      const inside = x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom;
      applyZoom({ mode: 'custom', scale, anchor: inside
        ? { x: x - rect.left, y: y - rect.top }
        : { x: rect.width / 2, y: rect.height / 2 } });
    };
    // WebKit reports a cumulative pinch scale, Chromium sends Ctrl+wheel deltas.
    let gestureScale = 0;
    const gesture = (event: Event) => {
      event.preventDefault();
      if (event.type === 'gesturestart') gestureScale = zoomScaleRef.current;
      else if (event.type === 'gestureend') gestureScale = 0;
      else {
        const { scale, clientX, clientY } = event as MouseEvent & { scale: number };
        if (gestureScale && scale > 0) zoomAt(gestureScale * scale, clientX, clientY);
      }
    };
    const onWheel = (event: WheelEvent) => {
      if (!event.ctrlKey && !event.metaKey) return;
      event.preventDefault();
      if (gestureScale) return;
      const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? stage.clientHeight : 1;
      zoomAt(zoomScaleRef.current * Math.exp(-event.deltaY * unit * 0.002), event.clientX, event.clientY);
    };
    const gestures = ['gesturestart', 'gesturechange', 'gestureend'];
    gestures.forEach(type => stage.addEventListener(type, gesture, { passive: false }));
    stage.addEventListener('wheel', onWheel, { passive: false });
    return () => {
      stage.removeEventListener('wheel', onWheel);
      gestures.forEach(type => stage.removeEventListener(type, gesture));
    };
  }, [open, applyZoom]);

  useEffect(() => {
    if (!open) return;
    const onResize = () => {
      applyZoom({ mode: zoomModeRef.current, preserveCenter: true });
      adjustVinfoHeight();
    };
    const observer = new ResizeObserver(onResize);
    if (stageRef.current) observer.observe(stageRef.current);
    window.addEventListener('resize', onResize);
    window.addEventListener('orientationchange', onResize);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', onResize);
      window.removeEventListener('orientationchange', onResize);
    };
  }, [open, applyZoom, fitGridToImage, adjustVinfoHeight]);

  useEffect(() => {
    if (!open || !currentPhoto || currentPhoto.exif.lens_model) return;
    const sp = currentSp;
    let cancelled = false;
    PhotosApi.getLens(sp)
      .then((data) => {
        if (cancelled || currentSpRef.current !== sp) return;
        if (data?.lens_model) {
          dispatch(setLens({ subpath: sp, lens: data.lens_model }));
        }
      })
      .catch(() => {
        /* lens fallback is best-effort */
      });
    return () => {
      cancelled = true;
    };
  }, [open, currentSp, currentPhoto, dispatch]);

  // 换一张照片就把上一张的失败提示清掉，不然它会挂在无关的那张下面
  useEffect(() => {
    setRegError(null);
    setSpotError(null);
  }, [currentSp]);

  const handleRecognizeReg = useCallback(() => {
    if (!currentPhoto || regBusy) return;
    const sp = currentSp;
    setRegBusy(true);
    setRegError(null);
    PhotosApi.ocrRegistration(sp)
      .then((data) => {
        // 文件名读得出机号时后端以文件名为准，前端跟着同一个口径回写
        const fromName = (data.name_regs?.length ?? 0) > 0;
        dispatch(
          setRegs({
            subpath: sp,
            regs: fromName ? (data.name_regs ?? []) : data.regs,
            source: fromName ? 'name' : 'ocr',
          }),
        );
        if (!fromName && data.regs.length === 0 && currentSpRef.current === sp) {
          message.info('机身文字里没读出机号');
        }
      })
      .catch((error) => {
        if (currentSpRef.current === sp) setRegError(errorText(error, '识别失败'));
      })
      .finally(() => setRegBusy(false));
  }, [currentPhoto, currentSp, dispatch, message, regBusy]);

  // 档案是「这个文件夹」的属性，不是这张照片的，所以保存/删除只碰档案表
  const handleSaveSpot = useCallback(
    async (spot: Spot) => {
      if (!currentPhoto || spotBusy) return;
      const folder = spotKey(currentPhoto.folder);
      setSpotBusy(true);
      try {
        await SpotsApi.save({ folder, ...spot });
        dispatch(putSpot({ folder, spot }));
        setSpotOpen(false);
        message.success(`已记下「${spot.name}」`);
      } catch (error) {
        message.error(errorText(error, '档案保存失败'));
      } finally {
        setSpotBusy(false);
      }
    },
    [currentPhoto, dispatch, message, spotBusy],
  );

  const handleDeleteSpot = useCallback(async () => {
    if (!currentPhoto || spotBusy) return;
    const folder = spotKey(currentPhoto.folder);
    setSpotBusy(true);
    try {
      await SpotsApi.remove(folder);
      dispatch(dropSpot(folder));
      setSpotOpen(false);
      message.success('档案已删除');
    } catch (error) {
      message.error(errorText(error, '档案删除失败'));
    } finally {
      setSpotBusy(false);
    }
  }, [currentPhoto, dispatch, message, spotBusy]);

  const handleApplySpot = useCallback(() => {
    if (!currentPhoto || spotBusy) return;
    const sp = currentSp;
    setSpotBusy(true);
    setSpotError(null);
    SpotsApi.apply(sp)
      .then((data) => {
        // 后端只回 GPS 四件套，其余 EXIF 保持本机读出来的样子
        dispatch(patchPhotoExif({ subpath: sp, patch: gpsFromSpotExif(data.exif) }));
        message.success('坐标已补进这张照片的覆盖层，原图没动');
      })
      .catch((error) => {
        if (currentSpRef.current === sp) setSpotError(errorText(error, '补写失败'));
      })
      .finally(() => setSpotBusy(false));
  }, [currentPhoto, currentSp, dispatch, message, spotBusy]);

  const handleToggleEqualize = () => {
    if (!equalizeRef.current) {
      const img = imgRef.current;
      const canvas = canvasRef.current;
      if (!img || !canvas || !img.complete || !img.naturalWidth) return;
      const sp = currentSp;
      setSpinner(true);
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          const source = imgRef.current;
          const target = canvasRef.current;
          if (!source || !target || currentSpRef.current !== sp || !source.naturalWidth) {
            setSpinner(false);
            return;
          }
          const w = source.naturalWidth;
          const h = source.naturalHeight;
          const scale = Math.min(1, 2400 / Math.max(w, h));
          const cw = Math.max(1, Math.round(w * scale));
          const ch = Math.max(1, Math.round(h * scale));
          target.width = cw;
          target.height = ch;
          const ctx = target.getContext('2d', { willReadFrequently: true });
          if (!ctx) {
            setSpinner(false);
            return;
          }
          ctx.drawImage(source, 0, 0, cw, ch);
          let imageData: ImageData;
          try {
            imageData = ctx.getImageData(0, 0, cw, ch);
          } catch {
            setSpinner(false);
            return;
          }
          const data = imageData.data;
          const total = cw * ch;
          for (let channel = 0; channel < 3; channel += 1) {
            const histogram = new Uint32Array(256);
            for (let i = 0; i < total; i += 1) histogram[data[i * 4 + channel]] += 1;
            const cdf = new Uint32Array(256);
            let acc = 0;
            for (let i = 0; i < 256; i += 1) {
              acc += histogram[i];
              cdf[i] = acc;
            }
            let cdfMin = 0;
            for (let i = 0; i < 256; i += 1) {
              if (cdf[i] > 0) {
                cdfMin = cdf[i];
                break;
              }
            }
            const denom = total - cdfMin;
            const lut = new Uint8ClampedArray(256);
            for (let i = 0; i < 256; i += 1) {
              lut[i] = denom > 0 ? Math.round(((cdf[i] - cdfMin) / denom) * 255) : i;
            }
            for (let i = 0; i < total; i += 1) {
              data[i * 4 + channel] = lut[data[i * 4 + channel]];
            }
          }
          ctx.putImageData(imageData, 0, 0);
          equalizeRef.current = true;
          setEqualizeOn(true);
          setSpinner(false);
          requestAnimationFrame(() => {
            applyZoom({ mode: zoomModeRef.current, preserveCenter: true });
            fitGridToImage();
            refreshHistograms();
          });
        }),
      );
      return;
    }
    equalizeRef.current = false;
    setEqualizeOn(false);
    requestAnimationFrame(() => {
      applyZoom({ mode: zoomModeRef.current, preserveCenter: true });
      fitGridToImage();
      refreshHistograms();
    });
  };

  const toggleGrid = () => {
    const next = !gridOn;
    setGridOn(next);
    if (next) requestAnimationFrame(fitGridToImage);
  };

  const toggleFineGrid = () => {
    const next = !fineGridOn;
    setFineGridOn(next);
    if (next) requestAnimationFrame(fitGridToImage);
  };

  const toggleRgb = () => {
    const next = !rgbOn;
    setRgbOn(next);
    togglesRef.current.rgbOn = next;
    if (next) requestAnimationFrame(refreshHistograms);
    requestAnimationFrame(adjustVinfoHeight);
  };

  const toggleHist = () => {
    const next = !histOn;
    setHistOn(next);
    togglesRef.current.histOn = next;
    if (next) requestAnimationFrame(refreshHistograms);
    requestAnimationFrame(adjustVinfoHeight);
  };

  const toggleInfo = () => {
    setInfoOn(!infoOn);
    requestAnimationFrame(fitGridToImage);
  };

  const handleZoomChange = (value: string) => {
    if (value === 'custom') return;
    const mode = value as ZoomMode;
    applyZoom({ mode, preserveCenter: true });
    dispatch(setZoomMode(mode));
  };

  const handleToggleDelete = async (advance = false) => {
    if (readOnly || !currentSp || deleteBusy.current) return;
    deleteBusy.current = true;
    const undo = staged.deletes.has(currentSp);
    try {
      if (undo) {
        const op = (await StageApi.list()).find(item => item.kind === 'delete' && item.src === currentSp);
        if (op) await StageApi.remove(op.id);
      } else {
        await StageApi.stage({ kind: 'delete', src: currentSp });
      }
      const list = await StageApi.list();
      dispatch(setStagedOps(list));
      if (advance && !undo && currentSpRef.current === currentSp &&
          list.some(item => item.kind === 'delete' && item.src === currentSp)) {
        nextPhotoRef.current?.();
      }
    } catch (error) {
      message.error(`更新待删除列表失败：${errorText(error)}`);
    } finally {
      deleteBusy.current = false;
    }
  };

  const handleCullChange = (patch: Partial<CullTag>) => {
    if (!currentPhoto || !currentSp) return;
    if (readOnly) {
      message.warning('当前为只读模式，筛选标记不可写');
      return;
    }
    const previous: CullTag = {
      rating: currentPhoto.rating ?? 0,
      keep: currentPhoto.keep === true,
    };
    const next = { ...previous, ...patch };
    if (next.rating === previous.rating && next.keep === previous.keep) return;
    const sp = currentSp;
    dispatch(patchCull({ subpath: sp, patch: next }));
    if (!cullConfirmedRef.current.has(sp)) {
      cullConfirmedRef.current.set(sp, previous);
    }
    const seq = (cullSeqRef.current.get(sp) ?? 0) + 1;
    cullSeqRef.current.set(sp, seq);
    CullingApi.update(sp, patch)
      .then((tag) => {
        cullConfirmedRef.current.set(sp, { rating: tag.rating, keep: tag.keep });
      })
      .catch((error) => {
        // 同一张照片已经有更新的操作时，不回滚，后面的完整标签会覆盖服务端状态。
        if (cullSeqRef.current.get(sp) !== seq) return;
        const fallback = cullConfirmedRef.current.get(sp) ?? previous;
        dispatch(patchCull({ subpath: sp, patch: fallback }));
        message.error(errorText(error, '筛图标记保存失败'));
      });
  };

  const handleSetRating = (value: number, toggle = false) => {
    const previous = currentPhoto?.rating ?? 0;
    const rating = toggle && previous === value ? 0 : value;
    handleCullChange({ rating });
  };

  const handleCycleZoom = () => {
    const next: ZoomMode = zoomModeRef.current === 'actual' ? 'fit' : 'actual';
    applyZoom({ mode: next, preserveCenter: true });
    dispatch(setZoomMode(next));
  };

  const go = (delta: number) => {
    if (index == null) return;
    const next = Math.max(0, Math.min(photos.length - 1, index + delta));
    if (next !== index) onNavigate(next);
  };

  const nextPhotoRef = useRef<(() => void) | null>(null);
  useLayoutEffect(() => {
    nextPhotoRef.current = () => go(1);
    return () => { nextPhotoRef.current = null; };
  });

  const pan = usePhotoPan(currentSp, point => {
    if (zoomModeRef.current !== 'actual') center.current = point;
    handleCycleZoom();
  }, deferred, rememberCenter);

  const keyHandlerRef = useRef<(event: KeyboardEvent) => void>(() => {});
  keyHandlerRef.current = (event: KeyboardEvent) => {
    const active = document.activeElement as HTMLElement | null;
    const tag = active?.tagName;
    const inField = active?.isContentEditable || tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT';
    if (inField && event.key !== 'Escape') return;
    if (event.key === 'Escape') {
      onClose();
      return;
    }
    if (event.key === 'ArrowLeft') {
      go(-1);
      return;
    }
    if (event.key === 'ArrowRight') {
      go(1);
      return;
    }
    if (cullMode && /^[0-5]$/.test(event.key)) {
      event.preventDefault();
      if (!event.repeat) handleSetRating(Number(event.key));
      return;
    }
    if (event.key === 'Backspace' || event.key === 'Delete' || event.key.toLowerCase() === 'd') {
      if (event.defaultPrevented || event.isComposing || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
      event.preventDefault();
      if (!event.repeat && !readOnly && !document.querySelector('.ant-modal-confirm')) {
        void handleToggleDelete(event.key === 'Backspace');
      }
      return;
    }
    switch (event.key.toLowerCase()) {
      case 'e':
        handleToggleEqualize();
        break;
      case 'g':
        toggleGrid();
        break;
      case 'f':
        toggleFineGrid();
        break;
      case 'r':
        toggleRgb();
        break;
      case 'h':
        toggleHist();
        break;
      case 'i':
        toggleInfo();
        break;
      case 'z':
        handleCycleZoom();
        break;
      default:
        break;
    }
  };

  useEffect(() => {
    const blocked = keysDisabled || spotOpen || mapSettingsOpen || largeMapOpen;
    if (!open || blocked) return;
    const listener = (event: KeyboardEvent) => keyHandlerRef.current(event);
    window.addEventListener('keydown', listener);
    return () => window.removeEventListener('keydown', listener);
  }, [open, keysDisabled, spotOpen, mapSettingsOpen, largeMapOpen]);

  const chartCount = (rgbOn ? 1 : 0) + (histOn ? 1 : 0);
  const stageClasses = [
    infoOn || chartCount > 0 ? 'info-open' : '',
    infoOn ? 'exif-on-stage' : '',
    chartCount === 1 ? 'chart-open-one' : '',
    chartCount === 2 ? 'chart-open-two' : '',
  ]
    .filter(Boolean)
    .join(' ');
  const infoClasses = [
    infoOn || chartCount > 0 ? 'show' : '',
    infoOn ? 'exif-on' : '',
    chartCount > 0 ? 'charts-open' : '',
  ]
    .filter(Boolean)
    .join(' ');

  const effectiveMapState =
    currentSp && mapState.subpath === currentSp ? mapState : emptyMapState(currentSp);
  const hasMapData = !!currentPhoto && !!gpsMapData(currentPhoto.exif);
  const counter = index != null ? `${index + 1} / ${photos.length}` : '—';
  const currentRating = currentPhoto?.rating ?? 0;

  return (
    <>
      <div id="viewer" className={[open ? 'show' : '', cullMode ? 'cull' : ''].filter(Boolean).join(' ') || undefined}>
        {open && currentPhoto && (
          <>
            <div id="vtoolbar">
              <div id="v-toolbar-meta">
                <button
                  id="v-close"
                  className="icon"
                  title="返回图库 (Esc)"
                  aria-label="返回图库"
                  onClick={onClose}
                >
                  ←
                </button>
                <WorkspaceSwitch />
                <span id="v-name">
                  {currentPhoto.folder
                    ? `${currentPhoto.folder} / ${currentPhoto.filename}`
                    : currentPhoto.filename}
                </span>
                {isStaged && !readOnly && (
                  <span id="v-staged-pill" className="show">待删除</span>
                )}
                <span id="v-counter">{counter}</span>
              </div>
              <div id="v-toolbar-tools">
                  <button
                    id="v-equalize"
                    data-short="E"
                    title="检查污点 (E)"
                    className={equalizeOn ? 'active' : undefined}
                    onClick={handleToggleEqualize}
                  >
                    检查污点
                  </button>
                <button
                  id="v-gridbtn"
                  data-short="G"
                  title="居中 (G)"
                  className={gridOn ? 'active' : undefined}
                  onClick={toggleGrid}
                >
                  居中
                </button>
                <button
                  id="v-finegridbtn"
                  data-short="F"
                  title="地平 (F)"
                  className={fineGridOn ? 'active' : undefined}
                  onClick={toggleFineGrid}
                >
                  地平
                </button>
                <button
                  id="v-rgbbtn"
                  data-short="R"
                  title="RGB (R)"
                  className={rgbOn ? 'active' : undefined}
                  onClick={toggleRgb}
                >
                  RGB
                </button>
                <button
                  id="v-histbtn"
                  data-short="H"
                  title="直方图 (H)"
                  className={histOn ? 'active' : undefined}
                  onClick={toggleHist}
                >
                  直方图
                </button>
                {fullSize.status && (
                  <button
                    id="v-raw-status"
                    className={fullSize.status === 'error' ? 'raw-error' : undefined}
                    disabled={fullSize.status === 'loading' || (fullSize.status === 'ready' && !fullSize.forceRaw)}
                    onClick={fullSize.status === 'error' ? fullSize.retry : fullSize.toggle}
                    title={fullSize.status === 'camera' ? '当前显示全尺寸相机 JPEG，点击解码 RAW'
                      : fullSize.forceRaw ? '点击切回相机 JPEG' : undefined}
                  >
                    {fullSize.status === 'loading' ? '全尺寸解码…' : fullSize.status === 'camera' ? '相机 JPEG → RAW' : fullSize.status === 'ready' ? (fullSize.forceRaw ? 'RAW → JPEG' : '全尺寸 RAW') : '预览 · 重试全尺寸'}
                  </button>
                )}
                <select
                  id="v-zoom-sel"
                  title="查看比例"
                  value={zoomMode}
                  onChange={(event) => handleZoomChange(event.target.value)}
                >
                  <option value="fit">适合屏幕</option>
                  <option value="actual">100%</option>
                  <option value="fill">填满窗口</option>
                  <option value="custom" disabled hidden>{zoomPercent}%</option>
                </select>
                <button
                  id="v-info-btn"
                  data-short="I"
                  title="EXIF (I)"
                  className={infoOn ? 'active' : undefined}
                  onClick={toggleInfo}
                >
                  EXIF
                </button>
                {!readOnly && (
                  <>
                        <button
                          id="v-exif-edit-btn"
                          data-short="编"
                          title={exiftoolAvailable ? "编辑 EXIF" : "编辑原图需要安装 ExifTool 并重启应用"}
                          disabled={!exiftoolAvailable}
                          onClick={() => onOpenExifEdit(currentSp)}
                        >
                          编辑
                        </button>
                        <span className="vsep" />
                        <button
                          id="v-rename-btn"
                          data-short="重"
                          title="重命名"
                          onClick={() => onOpenFileOp('rename', currentSp)}
                        >
                          重命名
                        </button>
                        <button
                          id="v-move-btn"
                          data-short="移"
                          title="移动"
                          onClick={() => onOpenFileOp('move', currentSp)}
                        >
                          移动
                        </button>
                        <button
                          id="v-copy-btn"
                          data-short="复"
                          title="复制"
                          onClick={() => onOpenFileOp('copy', currentSp)}
                        >
                          复制
                        </button>
                    <button
                      id="v-delete-btn"
                      data-short="删"
                      title={`${isStaged ? '取消删除' : '删除'} (Backspace / Delete / D)`}
                      className={isStaged ? 'staged' : undefined}
                      onClick={() => void handleToggleDelete()}
                    >
                      {isStaged ? '取消删除' : '删除'}
                    </button>
                  </>
                )}
              </div>
            </div>

            <div id="vmain">
              <div
                id="vstage"
                ref={stageRef}
                className={stageClasses || undefined}
                onScroll={rememberCenter}
                {...pan}
              >
                <div id="v-content" data-zoom-image ref={contentRef} style={{ cursor: zoomMode === 'actual' ? 'zoom-out' : 'zoom-in' }}>
                  <img
                    id="v-img"
                    draggable={false}
                    ref={imgRef}
                    alt=""
                    src={fullSize.src}
                    style={{ display: equalizeOn ? 'none' : undefined }}
                    onLoad={handleImageLoad}
                    onError={() => setSpinner(false)}
                  />
                  <canvas
                    id="v-canvas"
                    ref={canvasRef}
                    style={{ display: equalizeOn ? 'block' : 'none' }}
                  />
                  <svg
                    id="v-grid"
                    ref={gridRef}
                    className={gridOn ? 'show' : undefined}
                    preserveAspectRatio="none"
                    viewBox="0 0 100 100"
                    xmlns="http://www.w3.org/2000/svg"
                  >
                    <g fill="none" stroke="currentColor" strokeWidth={1.5}>
                      <line x1="23.14" y1="0" x2="23.14" y2="100" />
                      <line x1="76.86" y1="0" x2="76.86" y2="100" />
                      <line x1="0" y1="28.04" x2="100" y2="28.04" />
                      <line x1="0" y1="71.96" x2="100" y2="71.96" />
                      <line x1="23.14" y1="50.00" x2="76.86" y2="50.00" />
                      <line x1="50.00" y1="28.04" x2="50.00" y2="71.96" />
                    </g>
                  </svg>
                  <div
                    id="v-finegrid"
                    ref={fineGridRef}
                    className={fineGridOn ? 'show' : undefined}
                  />
                </div>
                <button
                  className="nav-arrow"
                  id="v-prev"
                  title="上一张 (←)"
                  disabled={index === 0}
                  onClick={() => go(-1)}
                >
                  ‹
                </button>
                <button
                  className="nav-arrow"
                  id="v-next"
                  title="下一张 (→)"
                  disabled={index != null && index === photos.length - 1}
                  onClick={() => go(1)}
                >
                  ›
                </button>
                <div id="vspin" className={spinner ? 'show' : undefined} />
              </div>

              <div id="vinfo" ref={vinfoRef} className={infoClasses || undefined}>
                <InfoPanel
                  photo={currentPhoto}
                  rgbOn={rgbOn}
                  histOn={histOn}
                  rgbPaths={rgbPaths}
                  histPath={histPath}
                  gpsSettings={gpsSettings}
                  gpsMapState={effectiveMapState}
                  gpsCustomLength={gpsCustomLength}
                  coordModes={coordModes}
                  readOnly={readOnly}
                  ocrAvailable={ocrAvailable}
                  regBusy={regBusy}
                  regError={regError}
                  spot={spotArchive}
                  spotBusy={spotBusy}
                  spotError={spotError}
                  onGpsSettingsChange={(next) => dispatch(setGpsSettings(next))}
                  onGpsMapStateChange={(updater) => setMapState(updater)}
                  onGpsCustomLengthChange={(value) =>
                    dispatch(setGpsCustomAircraftLength(value))
                  }
                  onToggleCoordMode={(type) =>
                    setCoordModes((current) => ({
                      ...current,
                      [type]: current[type] === 'decimal' ? 'dms' : 'decimal',
                    }))
                  }
                  onOpenLargeMap={() => setLargeMapOpen(true)}
                  onOpenMapSettings={() => setMapSettingsOpen(true)}
                  onRecognizeReg={handleRecognizeReg}
                  onEditSpot={() => setSpotOpen(true)}
                  onApplySpot={handleApplySpot}
                />
              </div>
            </div>

            {cullMode && (
              <div id="vcull" style={{ '--film-height': `${filmHeight}px` } as CSSProperties}>
                <div
                  id="vfilm-resize"
                  role="separator"
                  tabIndex={0}
                  aria-label="缩略图高度"
                  aria-valuemin={40}
                  aria-valuemax={180}
                  aria-valuenow={filmHeight}
                  title="上下拖动调整缩略图高度，双击恢复默认"
                  onDoubleClick={() => updateHeight(84)}
                  onKeyDown={event => {
                    if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
                    event.preventDefault();
                    updateHeight(filmHeight + (event.key === 'ArrowUp' ? 8 : -8));
                  }}
                  onPointerDown={event => {
                    if (event.button !== 0 || !event.isPrimary) return;
                    const item = event.currentTarget.parentElement?.querySelector<HTMLElement>('.v-film-item');
                    resizeStart.current = { y: event.clientY, height: item?.offsetHeight ?? filmHeight };
                    event.currentTarget.setPointerCapture(event.pointerId);
                  }}
                  onPointerMove={event => {
                    const start = resizeStart.current;
                    if (start && event.currentTarget.hasPointerCapture(event.pointerId)) {
                      updateHeight(start.height + start.y - event.clientY);
                    }
                  }}
                  onLostPointerCapture={() => { resizeStart.current = null; }}
                />
                <div id="vcull-bar">
                  <span id="vcull-scope">
                    {photos[0]?.folder || '(根目录)'} · {photos.length} 张
                  </span>
                  <div id="vcull-rating" role="group" aria-label="评分">
                    {[1, 2, 3, 4, 5].map((n) => {
                      const active = currentRating >= n;
                      return (
                        <button
                          key={n}
                          type="button"
                          className={`v-star${active ? ' active' : ''}`}
                          aria-label={currentRating === n ? `取消 ${n} 星评分` : `${n} 星`}
                          aria-pressed={active}
                          title={currentRating === n ? '取消评分' : `${n} 星`}
                          disabled={readOnly}
                          onClick={() => handleSetRating(n, true)}
                        >
                          ★
                        </button>
                      );
                    })}
                  </div>
                  {onOpenStaged && !readOnly && (
                    <button id="vcull-staged" type="button" onClick={onOpenStaged}>
                      待处理（{stagedOps.length}）
                    </button>
                  )}
                </div>
                <Filmstrip deletes={staged.deletes} photos={photos} index={index ?? 0} onNavigate={onNavigate} />
              </div>
            )}
          </>
        )}
      </div>

      {open && currentPhoto && (
        <>
          <MapSettingsModal
            open={mapSettingsOpen}
            settings={gpsSettings}
            onClose={() => setMapSettingsOpen(false)}
            onChange={(next) => dispatch(setGpsSettings(next))}
          />
          <SpotEditorModal
            open={spotOpen}
            folder={currentPhoto.folder}
            spot={spotArchive}
            photoExif={currentPhoto.exif}
            archive={spots}
            onClose={() => setSpotOpen(false)}
            onSave={handleSaveSpot}
            onDelete={handleDeleteSpot}
          />
          <Modal
            open={largeMapOpen}
            onCancel={() => setLargeMapOpen(false)}
            title="地图"
            footer={null}
            width={1120}
            style={{ maxWidth: '92vw', top: 24 }}
            destroyOnHidden
          >
            {hasMapData ? (
              <GpsMapSection
                exif={currentPhoto.exif}
                variant="large"
                settings={gpsSettings}
                mapState={effectiveMapState}
                customLength={gpsCustomLength}
                onSettingsChange={(next) => dispatch(setGpsSettings(next))}
                onStateChange={(updater) => setMapState(updater)}
                onCustomLengthChange={(value) =>
                  dispatch(setGpsCustomAircraftLength(value))
                }
                onOpenLarge={() => undefined}
                onOpenSettings={() => setMapSettingsOpen(true)}
              />
            ) : (
              <div className="gps-map-empty">当前照片没有 GPS 信息</div>
            )}
          </Modal>
        </>
      )}
    </>
  );
}

// Keep the full scroll range while mounting only the visible thumbnails and a small margin.
function Filmstrip({ photos, index, onNavigate, deletes }: Pick<ViewerProps, 'photos' | 'onNavigate'> & { index: number; deletes: ReadonlySet<string> }) {
  const ref = useRef<HTMLDivElement>(null);
  const count = photos.length;
  const [range, setRange] = useState({ start: 0, end: 32, pitch: 100, gap: 6 });
  useLayoutEffect(() => {
    const strip = ref.current;
    if (!strip) return;
    const measure = (center: boolean) => {
      const item = strip.querySelector<HTMLElement>('.v-film-item');
      if (!item || !strip.clientWidth) return;
      const gap = parseFloat(getComputedStyle(strip).columnGap) || 0;
      const pitch = item.offsetWidth + gap;
      if (!pitch) return;
      const left = center ? Math.max(0, (index + 0.5) * pitch - (strip.clientWidth + gap) / 2) : strip.scrollLeft;
      const start = Math.max(0, Math.floor(left / pitch) - 8);
      const end = Math.min(count, Math.ceil((left + strip.clientWidth) / pitch) + 8);
      setRange(old => old.start === start && old.end === end && old.pitch === pitch && old.gap === gap
        ? old : { start, end, pitch, gap });
      if (center) strip.scrollLeft = left;
    };
    const scroll = () => measure(false);
    const resize = new ResizeObserver(() => measure(true));
    resize.observe(strip);
    strip.addEventListener('scroll', scroll, { passive: true });
    measure(true);
    return () => {
      resize.disconnect();
      strip.removeEventListener('scroll', scroll);
    };
  }, [index, count, range.pitch]);
  const start = range.start < count ? range.start : 0;
  const end = Math.min(count, range.end);
  const spacer = (n: number) => n > 0
    ? <span aria-hidden="true" style={{ flex: `0 0 ${n * range.pitch - range.gap}px` }} /> : null;
  return (
    <div id="vfilmstrip" ref={ref} role="group" aria-label="当前文件夹照片" data-count={count}>
      {spacer(start)}
      {photos.slice(start, end).map((photo, offset) => {
        const i = start + offset;
        const deleted = deletes.has(subpath(photo));
        const rating = photo.rating ?? 0;
        return (
          <button
            key={subpath(photo)}
            type="button"
            className={[
              'v-film-item',
              deleted ? 'pending-delete' : '',
              i === index ? 'active' : '',
            ].filter(Boolean).join(' ')}
            aria-current={i === index ? 'true' : undefined}
            aria-label={`${photo.filename}${deleted ? '，待删除' : ''}`}
            title={photo.filename}
            onClick={() => onNavigate(i)}
          >
            <img
              src={thumbUrl(photo)}
              alt=""
              loading="lazy"
              decoding="async"
              draggable={false}
            />
            {deleted && <span className="v-film-delete">待删除</span>}
            {rating > 0 && <span className="v-film-star">★{rating}</span>}
          </button>
        );
      })}
      {spacer(count - end)}
    </div>
  );
}
