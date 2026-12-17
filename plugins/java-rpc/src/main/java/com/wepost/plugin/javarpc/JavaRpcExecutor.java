package com.wepost.plugin.javarpc;

import com.alibaba.fastjson2.JSON;
import com.alibaba.fastjson2.JSONArray;
import com.alibaba.fastjson2.JSONObject;
import com.alibaba.fastjson2.JSONWriter;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.ObjectInputStream;
import java.io.ObjectOutputStream;
import java.io.ObjectStreamClass;
import java.io.OutputStream;
import java.io.PrintStream;
import java.io.PushbackInputStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.Type;
import java.net.HttpURLConnection;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.zip.GZIPInputStream;

/**
 * WePost Java Serialization RPC Executor.
 *
 * Protocol:
 *   stdin  -> JSON: { url, headers, timeoutMs, pluginConfig, payload }
 *   stdout -> JSON: { ok, status, durationMs, headers, body, rawError }
 *   stderr -> Diagnostic logs / stack traces (never pollutes stdout)
 */
public final class JavaRpcExecutor {

    private static final String DEFAULT_COMMON_REQ_CLASS =
            "com.travelsky.blueskycenter.actions.transfermodel.CommonReq";

    public static void main(String[] args) {
        final PrintStream protocolOut = System.out;
        // Redirect System.out to System.err so contract JARs / frameworks never pollute stdout JSON
        System.setOut(System.err);

        final long startNanos = System.nanoTime();
        Map<String, Object> result = new LinkedHashMap<String, Object>();
        result.put("ok", false);
        result.put("status", 0);
        result.put("durationMs", 0L);
        result.put("headers", new LinkedHashMap<String, String>());
        result.put("body", null);
        result.put("rawError", null);

        URLClassLoader jarClassLoader = null;
        try {
            String stdinRaw = readAllUtf8(System.in).trim();
            if (stdinRaw.isEmpty()) {
                throw new IllegalArgumentException("Empty stdin JSON payload");
            }

            JSONObject input = JSON.parseObject(stdinRaw);
            String urlStr = trimToEmpty(input.getString("url"));
            if (urlStr.isEmpty()) {
                throw new IllegalArgumentException("Target URL is required");
            }

            int timeoutMs = input.getIntValue("timeoutMs");
            if (timeoutMs <= 0) {
                timeoutMs = 30000;
            }

            JSONObject headersJson = input.getJSONObject("headers");
            JSONObject payload = input.getJSONObject("payload");
            if (payload == null) {
                throw new IllegalArgumentException("Missing 'payload' object in stdin JSON");
            }

            List<String> jarPaths = extractStringList(payload.get("jarPaths"));
            String serviceName = trimToEmpty(payload.getString("serviceName"));
            String methodName = trimToEmpty(payload.getString("methodName"));
            boolean gzipResponse = payload.containsKey("gzipResponse")
                    ? payload.getBooleanValue("gzipResponse")
                    : true;
            String reqClassName = trimToEmpty(payload.getString("reqClassName"));
            if (reqClassName.isEmpty()) {
                reqClassName = DEFAULT_COMMON_REQ_CLASS;
            }

            if (serviceName.isEmpty()) {
                throw new IllegalArgumentException("Field 'serviceName' is required");
            }
            if (methodName.isEmpty()) {
                throw new IllegalArgumentException("Field 'methodName' is required");
            }

            JSONArray paramsArray = parseParamsArray(payload.get("params"));

            // 1. Collect JAR URLs and create URLClassLoader
            List<URL> jarUrls = collectJarUrls(jarPaths);
            if (jarUrls.isEmpty()) {
                throw new IllegalArgumentException(
                        "No valid .jar files found in jarPaths: " + jarPaths);
            }
            jarClassLoader = new URLClassLoader(
                    jarUrls.toArray(new URL[0]),
                    JavaRpcExecutor.class.getClassLoader()
            );
            Thread.currentThread().setContextClassLoader(jarClassLoader);

            // 2. Load service class and resolve target method
            Class<?> serviceClass = Class.forName(serviceName, false, jarClassLoader);
            Method targetMethod = resolveTargetMethod(serviceClass, methodName, paramsArray.size());
            Type[] paramTypes = targetMethod.getGenericParameterTypes();

            // 3. Deserialize JSON array items into exact Java parameter objects
            Object[] javaParams = new Object[paramTypes.length];
            for (int i = 0; i < paramTypes.length; i++) {
                Object rawItem = i < paramsArray.size() ? paramsArray.get(i) : null;
                if (rawItem == null) {
                    javaParams[i] = null;
                } else {
                    String itemJson = JSON.toJSONString(rawItem);
                    javaParams[i] = JSON.parseObject(itemJson, paramTypes[i]);
                }
            }

            // 4. Construct CommonReq via reflection (no compile-time binding)
            Object commonReq = buildCommonReq(jarClassLoader, reqClassName, serviceName, methodName, javaParams);

            // 5. Serialize CommonReq using ObjectOutputStream
            byte[] serializedBody = serializeObject(commonReq);

            // 6. Send HTTP POST request
            HttpURLConnection conn = (HttpURLConnection) new URL(urlStr).openConnection();
            conn.setRequestMethod("POST");
            conn.setDoOutput(true);
            conn.setDoInput(true);
            conn.setConnectTimeout(Math.min(timeoutMs, 10000));
            conn.setReadTimeout(timeoutMs);

            boolean hasContentType = false;
            if (headersJson != null) {
                for (Map.Entry<String, Object> entry : headersJson.entrySet()) {
                    if (entry.getKey() != null && entry.getValue() != null) {
                        String k = entry.getKey().trim();
                        if (!k.isEmpty()) {
                            if ("content-type".equalsIgnoreCase(k)) {
                                hasContentType = true;
                            }
                            conn.setRequestProperty(k, String.valueOf(entry.getValue()));
                        }
                    }
                }
            }
            if (!hasContentType) {
                conn.setRequestProperty("Content-Type", "application/x-java-serialized-object");
            }
            conn.setRequestProperty("Content-Length", String.valueOf(serializedBody.length));

            try (OutputStream os = conn.getOutputStream()) {
                os.write(serializedBody);
                os.flush();
            }

            int status = conn.getResponseCode();
            result.put("status", status);

            Map<String, String> respHeaders = new LinkedHashMap<String, String>();
            for (Map.Entry<String, List<String>> h : conn.getHeaderFields().entrySet()) {
                if (h.getKey() != null && h.getValue() != null && !h.getValue().isEmpty()) {
                    respHeaders.put(h.getKey(), String.join(", ", h.getValue()));
                }
            }
            result.put("headers", respHeaders);

            InputStream rawStream = status >= 400 ? conn.getErrorStream() : conn.getInputStream();
            if (rawStream == null) {
                result.put("ok", status >= 200 && status < 300);
                result.put("body", null);
            } else {
                byte[] respBytes = readAllBytes(rawStream);
                if (respBytes.length == 0) {
                    result.put("ok", status >= 200 && status < 300);
                    result.put("body", null);
                } else {
                    Object respObj = deserializeResponse(respBytes, gzipResponse, jarClassLoader);
                    Object jsonBody = normalizeResponseObject(respObj);
                    result.put("body", jsonBody);

                    // Check if CommonResp carries a server-side exception
                    Throwable remoteEx = extractRemoteException(respObj);
                    if (remoteEx != null) {
                        result.put("ok", true);
                        result.put("rawError", remoteEx.getClass().getName() + ": " + remoteEx.getMessage());
                    } else {
                        result.put("ok", status >= 200 && status < 400);
                        if (status >= 400) {
                            result.put("rawError", "HTTP " + status + " from RPC endpoint");
                        }
                    }
                }
            }
        } catch (Throwable t) {
            t.printStackTrace(System.err);
            result.put("ok", false);
            result.put("rawError", formatThrowable(t));
        } finally {
            if (jarClassLoader != null) {
                try {
                    jarClassLoader.close();
                } catch (IOException ignored) {
                }
            }
            long durationMs = (System.nanoTime() - startNanos) / 1_000_000L;
            result.put("durationMs", durationMs);

            String outJson = JSON.toJSONString(result, JSONWriter.Feature.ReferenceDetection);
            protocolOut.println(outJson);
            protocolOut.flush();
        }
    }

    private static List<URL> collectJarUrls(List<String> paths) throws IOException {
        List<URL> urls = new ArrayList<URL>();
        for (String raw : paths) {
            if (raw == null || raw.trim().isEmpty()) {
                continue;
            }
            File f = new File(raw.trim());
            if (!f.exists()) {
                System.err.println("[wepost-java-rpc] Warning: jarPath does not exist: " + raw);
                continue;
            }
            if (f.isFile() && f.getName().toLowerCase().endsWith(".jar")) {
                urls.add(f.toURI().toURL());
            } else if (f.isDirectory()) {
                scanJarsInDirectory(f, urls);
            }
        }
        return urls;
    }

    private static void scanJarsInDirectory(File dir, List<URL> out) throws IOException {
        File[] children = dir.listFiles();
        if (children == null) {
            return;
        }
        Arrays.sort(children);
        for (File child : children) {
            if (child.isDirectory()) {
                scanJarsInDirectory(child, out);
            } else if (child.isFile() && child.getName().toLowerCase().endsWith(".jar")) {
                out.add(child.toURI().toURL());
            }
        }
    }

    private static Method resolveTargetMethod(Class<?> clazz, String methodName, int argCount)
            throws NoSuchMethodException {
        List<Method> exactMatches = new ArrayList<Method>();
        List<Method> nameMatches = new ArrayList<Method>();
        for (Method m : clazz.getMethods()) {
            if (m.getName().equals(methodName)) {
                nameMatches.add(m);
                if (m.getParameterTypes().length == argCount) {
                    exactMatches.add(m);
                }
            }
        }
        if (exactMatches.size() == 1) {
            return exactMatches.get(0);
        }
        if (exactMatches.size() > 1) {
            // Multiple overloads with same arity: pick first deterministically and log warning to stderr
            System.err.println("[wepost-java-rpc] Multiple overloads matched " + methodName
                    + " with " + argCount + " args; using " + exactMatches.get(0));
            return exactMatches.get(0);
        }
        if (nameMatches.isEmpty()) {
            throw new NoSuchMethodException(
                    "Method '" + methodName + "' not found on " + clazz.getName());
        }
        StringBuilder sb = new StringBuilder();
        for (Method m : nameMatches) {
            if (sb.length() > 0) sb.append(", ");
            sb.append(m.getName()).append("(").append(m.getParameterTypes().length).append(" args)");
        }
        throw new NoSuchMethodException(
                "Method '" + methodName + "' with " + argCount + " args not found on "
                        + clazz.getName() + ". Available: " + sb);
    }

    private static Object buildCommonReq(
            ClassLoader cl,
            String reqClassName,
            String serviceName,
            String methodName,
            Object[] params
    ) throws Exception {
        Class<?> reqClass = Class.forName(reqClassName, true, cl);
        Object req = reqClass.getDeclaredConstructor().newInstance();

        setPropertyFlexibly(req, new String[]{"servicename", "serviceName"}, serviceName);
        setPropertyFlexibly(req, new String[]{"methodname", "methodName"}, methodName);
        setPropertyFlexibly(req, new String[]{"params", "parameters", "args"}, params);

        return req;
    }

    private static void setPropertyFlexibly(Object target, String[] candidateNames, Object value)
            throws Exception {
        Class<?> cls = target.getClass();
        // 1. Try setter methods first
        for (String name : candidateNames) {
            String setter = "set" + Character.toUpperCase(name.charAt(0)) + name.substring(1);
            for (Method m : cls.getMethods()) {
                if (m.getName().equalsIgnoreCase(setter) && m.getParameterTypes().length == 1) {
                    if (value == null || m.getParameterTypes()[0].isAssignableFrom(value.getClass())) {
                        m.invoke(target, value);
                        return;
                    }
                }
            }
        }
        // 2. Fall back to direct field reflection across class hierarchy
        Class<?> cur = cls;
        while (cur != null && cur != Object.class) {
            for (Field f : cur.getDeclaredFields()) {
                for (String name : candidateNames) {
                    if (f.getName().equalsIgnoreCase(name)) {
                        f.setAccessible(true);
                        f.set(target, value);
                        return;
                    }
                }
            }
            cur = cur.getSuperclass();
        }
        throw new NoSuchFieldException(
                "Could not set any of " + Arrays.toString(candidateNames) + " on " + cls.getName());
    }

    private static byte[] serializeObject(Object obj) throws IOException {
        ByteArrayOutputStream baos = new ByteArrayOutputStream();
        try (ObjectOutputStream oos = new ObjectOutputStream(baos)) {
            oos.writeObject(obj);
            oos.flush();
        }
        return baos.toByteArray();
    }

    private static Object deserializeResponse(
            byte[] respBytes,
            boolean gzipResponse,
            final ClassLoader cl
    ) throws IOException, ClassNotFoundException {
        PushbackInputStream pbis = new PushbackInputStream(new ByteArrayInputStream(respBytes), 2);
        InputStream stream = pbis;
        if (gzipResponse && respBytes.length >= 2) {
            byte[] magic = new byte[2];
            int n = pbis.read(magic);
            if (n > 0) {
                pbis.unread(magic, 0, n);
            }
            if (n == 2 && (magic[0] & 0xFF) == 0x1F && (magic[1] & 0xFF) == 0x8B) {
                stream = new GZIPInputStream(pbis);
            }
        }
        try (ObjectInputStream ois = new ClassLoaderObjectInputStream(stream, cl)) {
            return ois.readObject();
        }
    }

    private static Object normalizeResponseObject(Object respObj) {
        if (respObj == null) {
            return null;
        }
        // Convert to a clean JSON tree via fastjson2 so nested VOs/DTOs serialize cleanly
        String json = JSON.toJSONString(respObj, JSONWriter.Feature.ReferenceDetection);
        return JSON.parse(json);
    }

    private static Throwable extractRemoteException(Object respObj) {
        if (respObj == null) {
            return null;
        }
        if (respObj instanceof Throwable) {
            return (Throwable) respObj;
        }
        String[] getters = new String[]{"getException", "getThrowable", "getError"};
        for (String g : getters) {
            try {
                Method m = respObj.getClass().getMethod(g);
                Object v = m.invoke(respObj);
                if (v instanceof Throwable) {
                    return (Throwable) v;
                }
            } catch (Throwable ignored) {
            }
        }
        return null;
    }

    private static JSONArray parseParamsArray(Object raw) {
        if (raw == null) {
            return new JSONArray();
        }
        if (raw instanceof JSONArray) {
            return (JSONArray) raw;
        }
        String str = String.valueOf(raw).trim();
        if (str.isEmpty()) {
            return new JSONArray();
        }
        JSONArray arr = JSON.parseArray(str);
        if (arr == null) {
            throw new IllegalArgumentException("Field 'params' must be a valid JSON array");
        }
        return arr;
    }

    private static List<String> extractStringList(Object raw) {
        List<String> list = new ArrayList<String>();
        if (raw instanceof List) {
            for (Object item : (List<?>) raw) {
                if (item != null && !String.valueOf(item).trim().isEmpty()) {
                    list.add(String.valueOf(item).trim());
                }
            }
        } else if (raw instanceof String) {
            for (String line : ((String) raw).split("[\r\n,]+")) {
                if (!line.trim().isEmpty()) {
                    list.add(line.trim());
                }
            }
        }
        return list;
    }

    private static String readAllUtf8(InputStream is) throws IOException {
        return new String(readAllBytes(is), StandardCharsets.UTF_8);
    }

    private static byte[] readAllBytes(InputStream is) throws IOException {
        ByteArrayOutputStream baos = new ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        int n;
        while ((n = is.read(buf)) != -1) {
            baos.write(buf, 0, n);
        }
        return baos.toByteArray();
    }

    private static String trimToEmpty(String s) {
        return s == null ? "" : s.trim();
    }

    private static String formatThrowable(Throwable t) {
        StringBuilder sb = new StringBuilder();
        Throwable cur = t;
        int depth = 0;
        while (cur != null && depth < 5) {
            if (depth > 0) sb.append(" -> ");
            sb.append(cur.getClass().getSimpleName());
            if (cur.getMessage() != null && !cur.getMessage().isEmpty()) {
                sb.append(": ").append(cur.getMessage());
            }
            cur = cur.getCause();
            depth++;
        }
        return sb.toString();
    }

    /**
     * ObjectInputStream that resolves domain classes using the dynamically loaded contract JAR ClassLoader.
     */
    private static final class ClassLoaderObjectInputStream extends ObjectInputStream {
        private final ClassLoader classLoader;

        ClassLoaderObjectInputStream(InputStream in, ClassLoader classLoader) throws IOException {
            super(in);
            this.classLoader = classLoader;
        }

        @Override
        protected Class<?> resolveClass(ObjectStreamClass desc)
                throws IOException, ClassNotFoundException {
            try {
                return Class.forName(desc.getName(), false, classLoader);
            } catch (ClassNotFoundException ex) {
                return super.resolveClass(desc);
            }
        }
    }
}
